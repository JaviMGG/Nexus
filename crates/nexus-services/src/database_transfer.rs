//! Estructuras completas de bases de datos: instalar plantillas, exportar una
//! base a JSON e importar JSON, dump SQL o archivo SQLite.
//!
//! Todo pasa por `DbTemplate` (tablas, campos, relaciones por clave y registros
//! donde una relación es un array con los títulos de los registros enlazados).
//! El SQL del usuario NUNCA se ejecuta: el dump se interpreta solo para
//! CREATE TABLE e INSERT, y los archivos SQLite se abren en modo solo lectura.

use std::collections::{HashMap, HashSet};

use nexus_core::{
    new_id, BaseExportResult, CreateDatabase, CreateDbBase, CreateDbField, CreateDbRecord,
    CreateDbView, DbBaseDetail, DbCardinality, DbField, DbFieldConfig, DbFieldKind, DbRecord,
    DbTemplate, DbTemplateField, DbTemplateTable, DbViewKind, NexusError, Result, UpdateDbRecord,
    UpdateDbView,
};
use nexus_db::repos;
use serde_json::{json, Map, Value};
use sqlx::{Connection, Row, TypeInfo, ValueRef};

use crate::databases::{remap_view_config, DatabaseService, MAX_IMPORT_ROWS};
use crate::validate;

const MAX_TABLES: usize = 30;
const MAX_FIELDS_PER_TABLE: usize = 100;
const MAX_SQL_BYTES: usize = 5 * 1024 * 1024;
const MAX_SQLITE_BYTES: usize = 25 * 1024 * 1024;

fn internal<E: std::fmt::Display>(e: E) -> NexusError {
    NexusError::Internal(format!("importación: {e}"))
}

/// Título de un registro: valor del primer campo, como texto (si lo tiene).
fn value_title(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Nombres de registros enlazados en un valor de relación (array de títulos o título suelto).
fn relation_names(v: &Value) -> Vec<String> {
    match v {
        Value::Array(items) => items.iter().filter_map(value_title).collect(),
        other => value_title(other).into_iter().collect(),
    }
}

fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() {
        "tabla".into()
    } else {
        s
    }
}

/// Comprueba la estructura antes de crear nada: nombres, claves, relaciones y títulos.
pub fn validate_blueprint(t: &DbTemplate) -> Result<()> {
    validate::title(&t.name, "el nombre de la base")?;
    if t.tables.is_empty() {
        return Err(NexusError::validation("la base no tiene tablas"));
    }
    if t.tables.len() > MAX_TABLES {
        return Err(NexusError::LimitExceeded(format!(
            "máximo {MAX_TABLES} tablas por base"
        )));
    }
    let mut keys = HashSet::new();
    for tt in &t.tables {
        if tt.key.is_empty() || !keys.insert(tt.key.clone()) {
            return Err(NexusError::validation(format!(
                "clave de tabla duplicada o vacía: {}",
                tt.key
            )));
        }
    }
    let mut titles: HashMap<&str, HashSet<String>> = HashMap::new();
    for tt in &t.tables {
        validate::title(&tt.name, "el nombre de la tabla")?;
        if tt.fields.is_empty() {
            return Err(NexusError::validation(format!(
                "la tabla «{}» no tiene campos",
                tt.name
            )));
        }
        if tt.fields.len() > MAX_FIELDS_PER_TABLE {
            return Err(NexusError::LimitExceeded(format!(
                "«{}»: máximo {MAX_FIELDS_PER_TABLE} campos",
                tt.name
            )));
        }
        if tt.sample_records.len() > MAX_IMPORT_ROWS {
            return Err(NexusError::LimitExceeded(format!(
                "«{}»: máximo {MAX_IMPORT_ROWS} registros",
                tt.name
            )));
        }
        let mut names = HashSet::new();
        for f in &tt.fields {
            validate::title(&f.name, "el nombre del campo")?;
            if !names.insert(f.name.clone()) {
                return Err(NexusError::validation(format!(
                    "campo duplicado en «{}»: {}",
                    tt.name, f.name
                )));
            }
            match (f.kind, &f.relation_to) {
                (DbFieldKind::Relation, Some(target)) if keys.contains(target) => {}
                (DbFieldKind::Relation, _) => {
                    return Err(NexusError::validation(format!(
                        "relación «{}» sin tabla destino válida",
                        f.name
                    )))
                }
                (_, Some(_)) => {
                    return Err(NexusError::validation(format!(
                        "«{}» solo puede apuntar a otra tabla si es relación",
                        f.name
                    )))
                }
                _ => {}
            }
        }
        let title_field = tt.fields[0].name.clone();
        let set = titles.entry(tt.key.as_str()).or_default();
        for rec in &tt.sample_records {
            if let Some(t) = rec.get(&title_field).and_then(value_title) {
                set.insert(t);
            }
        }
    }
    for tt in &t.tables {
        for rec in &tt.sample_records {
            for (k, v) in rec {
                let f = tt.fields.iter().find(|f| &f.name == k).ok_or_else(|| {
                    NexusError::validation(format!("«{}»: campo desconocido {k}", tt.name))
                })?;
                if let Some(target) = &f.relation_to {
                    for name in relation_names(v) {
                        if !titles
                            .get(target.as_str())
                            .is_some_and(|s| s.contains(&name))
                        {
                            return Err(NexusError::validation(format!(
                                "«{name}» no existe como registro de la tabla enlazada desde «{}»",
                                tt.name
                            )));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

impl DatabaseService {
    /// Crea una base completa a partir de una estructura: tablas, campos,
    /// registros (dos pasadas para resolver relaciones) y vistas.
    pub async fn install_blueprint(&self, t: &DbTemplate, actor: &str) -> Result<DbBaseDetail> {
        validate_blueprint(t)?;
        let base = self
            .create_base(
                CreateDbBase {
                    name: t.name.trim().to_string(),
                    description: t.description.clone(),
                    icon: t.icon.clone(),
                    color: t.color.clone(),
                },
                actor,
            )
            .await?;

        let mut table_ids: HashMap<String, String> = HashMap::new();
        for tt in &t.tables {
            let db = self
                .create(
                    CreateDatabase {
                        base_id: Some(base.id.clone()),
                        name: tt.name.clone(),
                        description: tt.description.clone(),
                        icon: tt.icon.clone(),
                        color: tt.color.clone(),
                    },
                    actor,
                )
                .await?;
            table_ids.insert(tt.key.clone(), db.id);
        }

        let mut table_fields: HashMap<String, HashMap<String, DbField>> = HashMap::new();
        for tt in &t.tables {
            let db_id = table_ids[&tt.key].clone();
            let mut by_name = HashMap::new();
            for tf in &tt.fields {
                let mut config = tf.config.clone();
                if let Some(target) = &tf.relation_to {
                    config.target_database_id = Some(table_ids[target].clone());
                }
                let f = self
                    .create_field(
                        &db_id,
                        CreateDbField {
                            name: tf.name.clone(),
                            kind: tf.kind,
                            config,
                            position: None,
                        },
                        actor,
                    )
                    .await?;
                by_name.insert(tf.name.clone(), f);
            }
            table_fields.insert(tt.key.clone(), by_name);
        }

        // Pasada 1: registros sin relaciones; se guardan los títulos y las relaciones pendientes.
        let mut record_by_title: HashMap<(String, String), String> = HashMap::new();
        let mut pending: Vec<(String, String, String, String, Vec<String>)> = Vec::new();
        for tt in &t.tables {
            let db_id = &table_ids[&tt.key];
            let fields = &table_fields[&tt.key];
            let title_field = tt.fields[0].name.clone();
            for sample in &tt.sample_records {
                let mut values = Map::new();
                let mut rels = Vec::new();
                for (name, v) in sample {
                    let tf = tt
                        .fields
                        .iter()
                        .find(|f| &f.name == name)
                        .expect("validado");
                    let field_id = fields[name].id.clone();
                    match &tf.relation_to {
                        Some(target) => rels.push((field_id, target.clone(), relation_names(v))),
                        None => {
                            values.insert(field_id, v.clone());
                        }
                    }
                }
                let rec = self
                    .create_record(db_id, CreateDbRecord { values }, actor)
                    .await?;
                if let Some(title) = sample.get(&title_field).and_then(value_title) {
                    record_by_title.insert((tt.key.clone(), title), rec.id.clone());
                }
                for (field_id, target, names) in rels {
                    pending.push((tt.key.clone(), rec.id.clone(), field_id, target, names));
                }
            }
        }

        // Pasada 2: relaciones (ids de los registros ya creados).
        for (table_key, record_id, field_id, target, names) in pending {
            if names.is_empty() {
                continue;
            }
            let ids: Vec<Value> = names
                .iter()
                .map(|n| {
                    record_by_title
                        .get(&(target.clone(), n.clone()))
                        .map(|id| Value::String(id.clone()))
                        .ok_or_else(|| {
                            NexusError::validation(format!("registro enlazado no encontrado: {n}"))
                        })
                })
                .collect::<Result<_>>()?;
            let mut values = Map::new();
            values.insert(field_id, Value::Array(ids));
            self.update_record(
                &table_ids[&table_key],
                &record_id,
                UpdateDbRecord { values },
                actor,
            )
            .await?;
        }

        // Vistas: la primera vista de tabla reutiliza la que crea cada tabla nueva.
        for tt in &t.tables {
            let db_id = table_ids[&tt.key].clone();
            let fields = &table_fields[&tt.key];
            let existing = repos::databases::list_views(&self.db, &db_id).await?;
            for (i, cv) in tt.views.iter().enumerate() {
                let mut config = cv.config.clone();
                remap_view_config(&mut config, fields, &tt.fields);
                if i == 0 && cv.kind == DbViewKind::Table {
                    if let Some(v) = existing.first() {
                        self.update_view(
                            &v.id,
                            UpdateDbView {
                                name: Some(cv.name.clone()),
                                kind: Some(cv.kind),
                                config: Some(config),
                            },
                        )
                        .await?;
                        continue;
                    }
                }
                self.create_view(
                    &db_id,
                    CreateDbView {
                        name: cv.name.clone(),
                        kind: cv.kind,
                        config,
                    },
                )
                .await?;
            }
        }
        self.get_base(&base.id).await
    }

    /// Estructura exportable de una base (mismo formato que las plantillas).
    pub async fn export_base(&self, base_id: &str) -> Result<DbTemplate> {
        let detail = self.get_base(base_id).await?;
        let mut keys: HashMap<String, String> = HashMap::new();
        let mut used = HashSet::new();
        for t in &detail.tables {
            let mut key = slug(&t.database.name);
            let mut n = 2;
            while !used.insert(key.clone()) {
                key = format!("{}_{n}", slug(&t.database.name));
                n += 1;
            }
            keys.insert(t.database.id.clone(), key);
        }

        // Carga de cada tabla y título de cada registro (primer campo).
        let mut loaded = Vec::new();
        let mut title_by_record: HashMap<String, String> = HashMap::new();
        for t in &detail.tables {
            let fields = repos::databases::list_fields(&self.db, &t.database.id).await?;
            let records = repos::databases::all_records(&self.db, &t.database.id).await?;
            if let Some(first) = fields.first() {
                for r in &records {
                    if let Some(title) = r.values.get(&first.id).and_then(value_title) {
                        title_by_record.insert(r.id.clone(), title);
                    }
                }
            }
            loaded.push((t, fields, records));
        }

        let mut tables = Vec::new();
        for (t, fields, records) in &loaded {
            let key = keys[&t.database.id].clone();
            let mut out_fields = Vec::new();
            let mut names: HashMap<String, String> = HashMap::new();
            for f in fields {
                let (kind, relation_to) = if f.kind == DbFieldKind::Relation {
                    let target = f
                        .config
                        .target_database_id
                        .as_deref()
                        .and_then(|id| keys.get(id));
                    match target {
                        Some(k) => (DbFieldKind::Relation, Some(k.clone())),
                        None => continue,
                    }
                } else {
                    (f.kind, None)
                };
                let mut config = f.config.clone();
                config.target_database_id = None;
                names.insert(f.id.clone(), f.name.clone());
                out_fields.push(DbTemplateField {
                    name: f.name.clone(),
                    kind,
                    config,
                    relation_to,
                });
            }
            let mut samples = Vec::new();
            for r in records {
                samples.push(export_record(r, fields, &title_by_record));
            }
            tables.push(DbTemplateTable {
                key,
                name: t.database.name.clone(),
                description: t.database.description.clone(),
                icon: t.database.icon.clone(),
                color: t.database.color.clone(),
                fields: out_fields,
                sample_records: samples,
                views: Vec::new(),
            });
        }

        Ok(DbTemplate {
            id: detail.summary.base.id.clone(),
            name: detail.summary.base.name.clone(),
            description: detail.summary.base.description.clone(),
            icon: detail.summary.base.icon.clone(),
            color: detail.summary.base.color.clone(),
            tables,
        })
    }

    pub async fn export_base_file(&self, base_id: &str, format: &str) -> Result<BaseExportResult> {
        let t = self.export_base(base_id).await?;
        let format = format.trim().to_lowercase();
        let filename = format!(
            "{}.{}",
            slug(&t.name),
            if format == "sqlite" {
                "sqlite"
            } else {
                &format
            }
        );
        let row_count = t.tables.iter().map(|t| t.sample_records.len() as i64).sum();
        let (mime, content, encoding) = match format.as_str() {
            "json" => {
                let mut v =
                    serde_json::to_value(&t).map_err(|e| NexusError::Internal(e.to_string()))?;
                if let Value::Object(map) = &mut v {
                    map.insert("format".into(), json!("nexus-base"));
                    map.insert("version".into(), json!(1));
                }
                let content = serde_json::to_string_pretty(&v)
                    .map_err(|e| NexusError::Internal(e.to_string()))?;
                ("application/json", content, "text".to_string())
            }
            "sql" => (
                "application/sql",
                export_blueprint_sql(&t)?,
                "text".to_string(),
            ),
            "sqlite" => {
                use base64::Engine;
                let bytes = export_blueprint_sqlite(&t).await?;
                let content = base64::engine::general_purpose::STANDARD.encode(bytes);
                ("application/vnd.sqlite3", content, "base64".to_string())
            }
            other => {
                return Err(NexusError::validation(format!(
                    "formato no soportado: {other} (usa json, sql o sqlite)"
                )))
            }
        };
        Ok(BaseExportResult {
            format,
            filename,
            mime: mime.to_string(),
            content,
            encoding,
            row_count,
        })
    }

    /// Importa una base desde JSON (formato de exportación), dump SQL o texto SQLite ya leído.
    pub async fn import_structure(
        &self,
        mut t: DbTemplate,
        name: Option<&str>,
        actor: &str,
    ) -> Result<DbBaseDetail> {
        if let Some(n) = name.map(str::trim).filter(|n| !n.is_empty()) {
            t.name = n.to_string();
        }
        self.install_blueprint(&t, actor).await
    }
}

fn export_record(
    r: &DbRecord,
    fields: &[DbField],
    title_by_record: &HashMap<String, String>,
) -> Map<String, Value> {
    let mut out = Map::new();
    for f in fields {
        if f.kind == DbFieldKind::Formula {
            continue;
        }
        let Some(v) = r.values.get(&f.id) else {
            continue;
        };
        if f.kind == DbFieldKind::Relation {
            let titles: Vec<Value> = v
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_str().and_then(|id| title_by_record.get(id)))
                .map(|t| Value::String(t.clone()))
                .collect();
            if !titles.is_empty() {
                out.insert(f.name.clone(), Value::Array(titles));
            }
        } else if !v.is_null() {
            out.insert(f.name.clone(), v.clone());
        }
    }
    out
}

fn export_columns(t: &DbTemplateTable) -> Vec<(String, &DbTemplateField)> {
    let mut used = HashSet::new();
    let mut columns = Vec::new();
    for f in t.fields.iter().filter(|f| f.kind.is_stored()) {
        let base = if f.name.trim().is_empty() {
            "campo"
        } else {
            f.name.trim()
        };
        let mut name = base.to_string();
        let mut n = 2;
        while !used.insert(name.clone()) {
            name = format!("{base}_{n}");
            n += 1;
        }
        columns.push((name, f));
    }
    columns
}

fn sql_type(kind: DbFieldKind) -> &'static str {
    match kind {
        DbFieldKind::Integer | DbFieldKind::Rating | DbFieldKind::Checkbox => "INTEGER",
        DbFieldKind::Decimal => "REAL",
        _ => "TEXT",
    }
}

fn quote_sql(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn sql_value(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "NULL".to_string(),
        Some(Value::Bool(b)) => i64::from(*b).to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => quote_sql(s),
        Some(Value::Array(items)) => {
            let text = items
                .iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    Value::Bool(b) => Some(b.to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("; ");
            quote_sql(&text)
        }
        Some(Value::Object(obj)) => quote_sql(&serde_json::to_string(obj).unwrap_or_default()),
    }
}

pub fn export_blueprint_sql(t: &DbTemplate) -> Result<String> {
    let mut sql = String::new();
    for table in &t.tables {
        let columns = export_columns(table);
        if columns.is_empty() {
            continue;
        }
        let qtable = quote_ident(&table.name);
        let names = columns
            .iter()
            .map(|(name, _)| quote_ident(name))
            .collect::<Vec<_>>()
            .join(", ");
        let defs = columns
            .iter()
            .map(|(name, f)| format!("{} {}", quote_ident(name), sql_type(f.kind)))
            .collect::<Vec<_>>()
            .join(", ");
        sql.push_str(&format!("DROP TABLE IF EXISTS {qtable};\n"));
        sql.push_str(&format!("CREATE TABLE {qtable} ({defs});\n"));
        for record in &table.sample_records {
            let values = columns
                .iter()
                .map(|(name, _)| sql_value(record.get(name)))
                .collect::<Vec<_>>()
                .join(", ");
            sql.push_str(&format!(
                "INSERT INTO {qtable} ({names}) VALUES ({values});\n"
            ));
        }
    }
    Ok(sql)
}

pub async fn export_blueprint_sqlite(t: &DbTemplate) -> Result<Vec<u8>> {
    let sql = export_blueprint_sql(t)?;
    let path = std::env::temp_dir().join(format!("nexus-export-{}.sqlite", new_id()));
    let opts = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true);
    let mut conn = sqlx::SqliteConnection::connect_with(&opts)
        .await
        .map_err(internal)?;
    sqlx::query("PRAGMA user_version = 0")
        .execute(&mut conn)
        .await
        .map_err(internal)?;
    for stmt in split_statements(&sql) {
        sqlx::query(&stmt)
            .execute(&mut conn)
            .await
            .map_err(internal)?;
    }
    conn.close().await.map_err(internal)?;
    let bytes = tokio::fs::read(&path).await.map_err(internal)?;
    let _ = tokio::fs::remove_file(&path).await;
    Ok(bytes)
}

// ---------------------------------------------------------------------------
// Entrada: JSON
// ---------------------------------------------------------------------------

pub fn parse_json_structure(content: &str) -> Result<DbTemplate> {
    if content.len() > MAX_SQL_BYTES {
        return Err(NexusError::LimitExceeded(
            "el archivo supera el máximo de 5 MB".into(),
        ));
    }
    let v: Value = serde_json::from_str(content)
        .map_err(|e| NexusError::validation(format!("JSON no válido: {e}")))?;
    if let Some(fmt) = v.get("format").and_then(Value::as_str) {
        if fmt != "nexus-base" {
            return Err(NexusError::validation(
                "el JSON no es una base de NEXUS (format distinto de nexus-base)",
            ));
        }
    }
    if v.get("tables").is_some() {
        return serde_json::from_value::<DbTemplate>(v)
            .map_err(|e| NexusError::validation(format!("estructura de base no válida: {e}")));
    }
    // JSON genérico: array de objetos u objeto con arrays de objetos -> inferir base.
    if let Some(t) = infer_template_from_json(&v)? {
        return Ok(t);
    }
    serde_json::from_value::<DbTemplate>(v)
        .map_err(|e| NexusError::validation(format!("estructura de base no válida: {e}")))
}

fn infer_template_from_json(v: &Value) -> Result<Option<DbTemplate>> {
    let mut tables: Vec<DbTemplateTable> = Vec::new();
    match v {
        Value::Array(arr) if !arr.is_empty() && arr.iter().all(Value::is_object) => {
            tables.push(infer_table("datos", "Datos importados", arr)?);
        }
        Value::Object(map) => {
            for (key, value) in map {
                let Value::Array(arr) = value else { continue };
                if arr.is_empty() || !arr.iter().all(Value::is_object) {
                    continue;
                }
                let name = humanize_key(key);
                tables.push(infer_table(key, &name, arr)?);
            }
        }
        _ => {}
    }
    if tables.is_empty() {
        return Ok(None);
    }
    if tables.len() > MAX_TABLES {
        return Err(NexusError::LimitExceeded(format!(
            "máximo {MAX_TABLES} tablas por base"
        )));
    }
    Ok(Some(DbTemplate {
        id: String::new(),
        name: "Base importada".into(),
        description: "Importada desde un JSON externo.".into(),
        icon: "database".into(),
        color: "blue".into(),
        tables,
    }))
}

fn humanize_key(key: &str) -> String {
    let s = key.replace(['_', '-'], " ").trim().to_string();
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Tabla".into(),
    }
}

fn infer_table(key: &str, name: &str, rows: &[Value]) -> Result<DbTemplateTable> {
    if rows.len() > MAX_IMPORT_ROWS {
        return Err(NexusError::LimitExceeded(format!(
            "«{name}»: máximo {MAX_IMPORT_ROWS} registros"
        )));
    }
    let mut columns: Vec<String> = Vec::new();
    for row in rows {
        let Some(obj) = row.as_object() else { continue };
        for k in obj.keys() {
            if !columns.contains(k) {
                columns.push(k.clone());
            }
        }
    }
    if columns.is_empty() {
        return Err(NexusError::validation(format!(
            "la tabla «{name}» no tiene columnas"
        )));
    }
    if columns.len() > MAX_FIELDS_PER_TABLE {
        return Err(NexusError::LimitExceeded(format!(
            "«{name}»: máximo {MAX_FIELDS_PER_TABLE} campos"
        )));
    }
    let fields = columns
        .iter()
        .map(|col| DbTemplateField {
            name: col.clone(),
            kind: infer_kind(col, rows),
            config: Default::default(),
            relation_to: None,
        })
        .collect::<Vec<_>>();

    let mut sample_records = Vec::new();
    for row in rows {
        let Some(obj) = row.as_object() else { continue };
        let mut rec = Map::new();
        for (col, field) in columns.iter().zip(fields.iter()) {
            let Some(v) = obj.get(col) else { continue };
            if v.is_null() {
                continue;
            }
            let coerced = coerce_inferred_value(field.kind, v);
            if !coerced.is_null() {
                rec.insert(col.clone(), coerced);
            }
        }
        sample_records.push(rec);
    }

    Ok(DbTemplateTable {
        key: slug(key),
        name: name.to_string(),
        description: String::new(),
        icon: "database".into(),
        color: "blue".into(),
        fields,
        sample_records,
        views: Vec::new(),
    })
}

fn infer_kind(col: &str, rows: &[Value]) -> DbFieldKind {
    let mut saw = false;
    let mut all_bool = true;
    let mut all_int = true;
    let mut all_num = true;
    let mut all_date = true;
    let mut all_datetime = true;
    let mut all_email = true;
    let mut all_url = true;
    let mut any_long = false;
    let col_lower = col.to_ascii_lowercase();

    for row in rows.iter().take(200) {
        let Some(v) = row.as_object().and_then(|o| o.get(col)) else {
            continue;
        };
        if v.is_null() {
            continue;
        }
        saw = true;
        match v {
            Value::Bool(_) => {
                all_int = false;
                all_num = false;
                all_date = false;
                all_datetime = false;
                all_email = false;
                all_url = false;
            }
            Value::Number(n) => {
                all_bool = false;
                all_date = false;
                all_datetime = false;
                all_email = false;
                all_url = false;
                if !(n.is_i64()
                    || n.is_u64()
                    || n.as_f64().map(|f| f.fract() == 0.0).unwrap_or(false))
                {
                    all_int = false;
                }
            }
            Value::String(s) => {
                all_bool = false;
                let st = s.trim();
                if st.is_empty() {
                    continue;
                }
                if st.len() > 280 || st.contains('\n') {
                    any_long = true;
                }
                let is_dt = chrono::NaiveDateTime::parse_from_str(st, "%Y-%m-%dT%H:%M:%S").is_ok()
                    || chrono::NaiveDateTime::parse_from_str(st, "%Y-%m-%d %H:%M:%S").is_ok()
                    || chrono::DateTime::parse_from_rfc3339(st).is_ok();
                let is_d = chrono::NaiveDate::parse_from_str(st, "%Y-%m-%d").is_ok();
                if !is_dt {
                    all_datetime = false;
                }
                if !(is_d && !is_dt) {
                    all_date = false;
                }
                let looks_email = st.contains('@') && st.contains('.') && !st.contains(' ');
                let looks_url = st.starts_with("http://") || st.starts_with("https://");
                if !looks_email {
                    all_email = false;
                }
                if !looks_url {
                    all_url = false;
                }
                if st.parse::<i64>().is_ok() {
                    // numeric string
                } else if st.parse::<f64>().is_ok() {
                    all_int = false;
                } else {
                    all_int = false;
                    all_num = false;
                }
            }
            _ => {
                all_bool = false;
                all_int = false;
                all_num = false;
                all_date = false;
                all_datetime = false;
                all_email = false;
                all_url = false;
                any_long = true;
            }
        }
    }
    if !saw {
        return DbFieldKind::Text;
    }
    if all_bool {
        return DbFieldKind::Checkbox;
    }
    if all_int && all_num {
        if matches!(
            col_lower.as_str(),
            "rating" | "puntuacion" | "puntuación" | "stars" | "estrellas"
        ) {
            return DbFieldKind::Rating;
        }
        return DbFieldKind::Integer;
    }
    if all_num {
        return DbFieldKind::Decimal;
    }
    if all_datetime {
        return DbFieldKind::Datetime;
    }
    if all_date {
        return DbFieldKind::Date;
    }
    if all_email {
        return DbFieldKind::Email;
    }
    if all_url {
        return DbFieldKind::Url;
    }
    if any_long {
        return DbFieldKind::LongText;
    }
    if matches!(
        col_lower.as_str(),
        "telefono" | "teléfono" | "phone" | "tel" | "movil" | "móvil"
    ) {
        return DbFieldKind::Phone;
    }
    DbFieldKind::Text
}

fn coerce_inferred_value(kind: DbFieldKind, v: &Value) -> Value {
    match kind {
        DbFieldKind::Checkbox => match v {
            Value::Bool(b) => json!(*b),
            Value::String(s) => json!(matches!(
                s.trim().to_lowercase().as_str(),
                "true" | "1" | "sí" | "si" | "yes" | "x"
            )),
            Value::Number(n) => json!(n.as_i64().unwrap_or(0) != 0),
            _ => Value::Null,
        },
        DbFieldKind::Integer => match v {
            Value::Number(n) => n
                .as_i64()
                .map(|i| json!(i))
                .unwrap_or_else(|| json!(n.as_f64().unwrap_or(0.0) as i64)),
            Value::String(s) => s
                .trim()
                .parse::<i64>()
                .map(|i| json!(i))
                .unwrap_or(Value::Null),
            _ => Value::Null,
        },
        DbFieldKind::Decimal | DbFieldKind::Rating => match v {
            Value::Number(n) => json!(n.as_f64().unwrap_or(0.0)),
            Value::String(s) => s
                .trim()
                .parse::<f64>()
                .map(|n| json!(n))
                .unwrap_or(Value::Null),
            _ => Value::Null,
        },
        DbFieldKind::Date
        | DbFieldKind::Datetime
        | DbFieldKind::Email
        | DbFieldKind::Url
        | DbFieldKind::Phone
        | DbFieldKind::Text => match v {
            Value::String(s) => json!(s),
            Value::Number(n) => json!(n.to_string()),
            Value::Bool(b) => json!(b.to_string()),
            other => json!(other.to_string()),
        },
        DbFieldKind::LongText => match v {
            Value::String(s) => json!(s),
            other => json!(serde_json::to_string(other).unwrap_or_else(|_| other.to_string())),
        },
        _ => match v {
            Value::String(s) => json!(s),
            other => json!(other.to_string()),
        },
    }
}

// ---------------------------------------------------------------------------
// Entrada: SQL (CREATE TABLE / INSERT INTO, sin ejecutar nada)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum RawValue {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Bool(bool),
}

#[derive(Debug, Clone)]
pub struct RawColumn {
    pub name: String,
    pub ty: String,
    pub pk: bool,
}

#[derive(Debug, Clone)]
pub struct RawFk {
    pub column: String,
    pub parent: String,
    pub parent_column: String,
}

#[derive(Debug, Clone, Default)]
pub struct RawTable {
    pub name: String,
    pub columns: Vec<RawColumn>,
    pub fks: Vec<RawFk>,
    pub rows: Vec<Vec<RawValue>>,
}

/// Divide por `sep` fuera de paréntesis y de literales/identificadores entrecomillados.
fn split_top(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut in_ident = false;
    for c in s.chars() {
        match c {
            '\'' if !in_ident => {
                in_str = !in_str;
                cur.push(c);
            }
            '"' if !in_str => {
                in_ident = !in_ident;
                cur.push(c);
            }
            '(' if !in_str && !in_ident => {
                depth += 1;
                cur.push(c);
            }
            ')' if !in_str && !in_ident => {
                depth -= 1;
                cur.push(c);
            }
            c if c == sep && depth == 0 && !in_str && !in_ident => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// Quita comentarios y separa sentencias por `;` fuera de literales.
fn split_statements(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_str = false;
    let mut in_ident = false;
    let mut it = sql.chars().peekable();
    while let Some(c) = it.next() {
        if !in_str && !in_ident {
            if c == '-' && it.peek() == Some(&'-') {
                for n in it.by_ref() {
                    if n == '\n' {
                        break;
                    }
                }
                continue;
            }
            if c == '/' && it.peek() == Some(&'*') {
                it.next();
                let mut prev = ' ';
                for n in it.by_ref() {
                    if prev == '*' && n == '/' {
                        break;
                    }
                    prev = n;
                }
                continue;
            }
        }
        match c {
            '\'' if !in_ident => {
                cur.push(c);
                if in_str && it.peek() == Some(&'\'') {
                    cur.push(it.next().unwrap_or('\''));
                } else {
                    in_str = !in_str;
                }
            }
            '"' if !in_str => {
                cur.push(c);
                in_ident = !in_ident;
            }
            ';' if !in_str && !in_ident => {
                let s = cur.trim();
                if !s.is_empty() {
                    out.push(s.to_string());
                }
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    let s = cur.trim();
    if !s.is_empty() {
        out.push(s.to_string());
    }
    out
}

/// Lee un identificador (entrecomillado o simple) y devuelve el resto.
fn read_ident(s: &str) -> (String, &str) {
    let s = s.trim_start();
    if let Some(rest) = s.strip_prefix('"') {
        let mut name = String::new();
        let mut chars = rest.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if c == '"' {
                if matches!(chars.peek(), Some((_, '"'))) {
                    name.push('"');
                    chars.next();
                    continue;
                }
                return (name, &rest[i + 1..]);
            }
            name.push(c);
        }
        return (name, "");
    }
    if let Some(rest) = s.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            return (rest[..end].to_string(), &rest[end + 1..]);
        }
    }
    let end = s
        .find(|c: char| c.is_whitespace() || c == '(' || c == ',' || c == ')')
        .unwrap_or(s.len());
    (s[..end].to_string(), &s[end..])
}

fn strip_keyword<'a>(s: &'a str, kw: &str) -> Option<&'a str> {
    let s = s.trim_start();
    if s.len() >= kw.len() && s[..kw.len()].eq_ignore_ascii_case(kw) {
        let rest = &s[kw.len()..];
        if rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == '(') {
            return Some(rest);
        }
    }
    None
}

fn parse_column_list(s: &str) -> Vec<String> {
    let inner = s.trim().trim_start_matches('(').trim_end_matches(')');
    split_top(inner, ',')
        .into_iter()
        .map(|c| read_ident(&c).0)
        .filter(|c| !c.trim().is_empty())
        .collect()
}

fn table_mut<'a>(tables: &'a mut Vec<RawTable>, name: &str) -> &'a mut RawTable {
    if let Some(i) = tables.iter().position(|t| t.name == name) {
        return &mut tables[i];
    }
    tables.push(RawTable {
        name: name.to_string(),
        ..Default::default()
    });
    tables.last_mut().expect("recién añadida")
}

fn parse_create(stmt: &str, tables: &mut Vec<RawTable>) -> Result<()> {
    let rest = strip_keyword(stmt, "CREATE TABLE").unwrap_or("");
    let rest = strip_keyword(rest, "IF NOT EXISTS").unwrap_or(rest);
    let (name, rest) = read_ident(rest);
    let open = rest
        .find('(')
        .ok_or_else(|| NexusError::validation(format!("CREATE TABLE {name} sin columnas")))?;
    let close = rest.rfind(')').unwrap_or(rest.len());
    let body = &rest[open + 1..close];
    let mut columns = Vec::new();
    let mut fks = Vec::new();
    let mut pk_cols: HashSet<String> = HashSet::new();
    for item in split_top(body, ',') {
        let upper = item.to_uppercase();
        if upper.starts_with("PRIMARY KEY") {
            pk_cols.extend(parse_column_list(&item["PRIMARY KEY".len()..]));
        } else if upper.starts_with("FOREIGN KEY") {
            let after = &item["FOREIGN KEY".len()..];
            let (cols, refs) = split_references(after);
            for (c, (parent, pcol)) in cols.into_iter().zip(refs) {
                fks.push(RawFk {
                    column: c,
                    parent,
                    parent_column: pcol,
                });
            }
        } else if ["CONSTRAINT", "UNIQUE", "CHECK", "KEY ", "INDEX"]
            .iter()
            .any(|k| upper.starts_with(k))
        {
            continue;
        } else {
            let (col, rest) = read_ident(&item);
            if col.trim().is_empty() {
                continue;
            }
            let rest_upper = rest.to_uppercase();
            let ty = rest.split_whitespace().next().unwrap_or("").to_string();
            let ty = if ty.to_uppercase().starts_with("PRIMARY")
                || ty.to_uppercase().starts_with("NOT")
                || ty.to_uppercase().starts_with("REFERENCES")
            {
                String::new()
            } else {
                ty
            };
            if rest_upper.contains("PRIMARY KEY") {
                pk_cols.insert(col.clone());
            }
            if let Some(pos) = rest_upper.find("REFERENCES") {
                let (parent, pcol) = parse_reference(&rest[pos + "REFERENCES".len()..]);
                if !parent.is_empty() {
                    fks.push(RawFk {
                        column: col.clone(),
                        parent,
                        parent_column: pcol,
                    });
                }
            }
            columns.push(RawColumn {
                name: col,
                ty,
                pk: false,
            });
        }
    }
    columns.retain(|c| !c.name.trim().is_empty());
    if columns.is_empty() {
        return Err(NexusError::validation(format!(
            "la tabla «{name}» no tiene columnas con nombre válido"
        )));
    }
    for c in &mut columns {
        c.pk = pk_cols.contains(&c.name);
    }
    let t = table_mut(tables, &name);
    t.columns = columns;
    t.fks = fks;
    Ok(())
}

/// Tras "REFERENCES" en una columna: "autores(id)" → ("autores", "id").
fn parse_reference(s: &str) -> (String, String) {
    let (parent, rest) = read_ident(s);
    let pcol = rest
        .find('(')
        .map(|open| {
            let close = rest.rfind(')').unwrap_or(rest.len());
            parse_column_list(&rest[open..close + 1])
                .into_iter()
                .next()
                .unwrap_or_default()
        })
        .unwrap_or_default();
    (parent, pcol)
}

/// "(a, b) REFERENCES t (x, y)" → ([a, b], [(t, x), (t, y)])
fn split_references(s: &str) -> (Vec<String>, Vec<(String, String)>) {
    let upper = s.to_uppercase();
    let Some(pos) = upper.find("REFERENCES") else {
        return (parse_column_list(s), Vec::new());
    };
    let cols = parse_column_list(&s[..pos]);
    let after = s[pos + "REFERENCES".len()..].trim_start();
    let (parent, rest) = read_ident(after);
    let pcols = if let Some(open) = rest.find('(') {
        let close = rest.rfind(')').unwrap_or(rest.len());
        parse_column_list(&rest[open..close + 1])
    } else {
        Vec::new()
    };
    let refs = cols
        .iter()
        .enumerate()
        .map(|(i, _)| (parent.clone(), pcols.get(i).cloned().unwrap_or_default()))
        .collect();
    (cols, refs)
}

fn parse_literal(tok: &str) -> Result<RawValue> {
    let t = tok.trim();
    if t.eq_ignore_ascii_case("NULL") {
        return Ok(RawValue::Null);
    }
    if t.eq_ignore_ascii_case("TRUE") {
        return Ok(RawValue::Bool(true));
    }
    if t.eq_ignore_ascii_case("FALSE") {
        return Ok(RawValue::Bool(false));
    }
    if let Some(inner) = t.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
        return Ok(RawValue::Text(inner.replace("''", "'")));
    }
    if let Ok(i) = t.parse::<i64>() {
        return Ok(RawValue::Int(i));
    }
    if let Ok(f) = t.parse::<f64>() {
        return Ok(RawValue::Real(f));
    }
    Err(NexusError::validation(format!(
        "valor no soportado en INSERT (solo literales): {t}"
    )))
}

fn parse_insert(stmt: &str, tables: &mut Vec<RawTable>) -> Result<()> {
    let rest = strip_keyword(stmt, "INSERT INTO")
        .ok_or_else(|| NexusError::validation("INSERT no soportado"))?;
    let (name, rest) = read_ident(rest);
    let rest = rest.trim_start();
    let (cols, rest) = if rest.starts_with('(') {
        let close = rest.find(')').ok_or_else(|| {
            NexusError::validation(format!("INSERT INTO {name}: lista de columnas sin cerrar"))
        })?;
        (Some(parse_column_list(&rest[..=close])), &rest[close + 1..])
    } else {
        (None, rest)
    };
    let values_part = strip_keyword(rest, "VALUES").ok_or_else(|| {
        NexusError::validation(format!(
            "INSERT INTO {name} sin VALUES (solo se soporta VALUES)"
        ))
    })?;
    let table = table_mut(tables, &name);
    let order: Vec<String> =
        cols.unwrap_or_else(|| table.columns.iter().map(|c| c.name.clone()).collect());
    if table.columns.is_empty() {
        table.columns = order
            .iter()
            .map(|n| RawColumn {
                name: n.clone(),
                ty: String::new(),
                pk: false,
            })
            .collect();
    }
    for tuple in split_top(values_part, ',') {
        let inner = tuple
            .trim()
            .strip_prefix('(')
            .and_then(|x| x.strip_suffix(')'))
            .ok_or_else(|| {
                NexusError::validation(format!("INSERT INTO {name}: tupla mal formada"))
            })?;
        let values: Vec<RawValue> = split_top(inner, ',')
            .iter()
            .map(|v| parse_literal(v))
            .collect::<Result<_>>()?;
        if values.len() != order.len() {
            return Err(NexusError::validation(format!(
                "INSERT INTO {name}: número de valores distinto de columnas"
            )));
        }
        let table = table_mut(tables, &name);
        let mut row = vec![RawValue::Null; table.columns.len()];
        for (col, v) in order.iter().zip(values) {
            if let Some(i) = table.columns.iter().position(|c| &c.name == col) {
                row[i] = v;
            }
        }
        table.rows.push(row);
    }
    Ok(())
}

/// Interpreta un dump SQL (CREATE TABLE + INSERT INTO ... VALUES). Ignora el resto.
pub fn parse_sql_dump(content: &str) -> Result<Vec<RawTable>> {
    if content.len() > MAX_SQL_BYTES {
        return Err(NexusError::LimitExceeded(
            "el archivo supera el máximo de 5 MB".into(),
        ));
    }
    let mut tables: Vec<RawTable> = Vec::new();
    for stmt in split_statements(content) {
        let upper = stmt.to_uppercase();
        if upper.starts_with("CREATE TABLE") {
            parse_create(&stmt, &mut tables)?;
        } else if upper.starts_with("INSERT INTO") {
            parse_insert(&stmt, &mut tables)?;
        }
    }
    if tables.is_empty() {
        return Err(NexusError::validation("el dump no contiene CREATE TABLE"));
    }
    Ok(tables)
}

// ---------------------------------------------------------------------------
// Entrada: SQLite (archivo copiado a temporal y abierto en solo lectura)
// ---------------------------------------------------------------------------

pub async fn parse_sqlite_bytes(bytes: &[u8]) -> Result<Vec<RawTable>> {
    if bytes.len() > MAX_SQLITE_BYTES {
        return Err(NexusError::LimitExceeded(
            "el archivo SQLite supera el máximo de 25 MB".into(),
        ));
    }
    if !bytes.starts_with(b"SQLite format 3\0") {
        return Err(NexusError::validation("el archivo no es una base SQLite"));
    }
    let path = std::env::temp_dir().join(format!("nexus-import-{}.sqlite", new_id()));
    tokio::fs::write(&path, bytes).await.map_err(internal)?;
    let result = read_sqlite_file(&path).await;
    let _ = tokio::fs::remove_file(&path).await;
    result
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub(crate) async fn read_sqlite_file(path: &std::path::Path) -> Result<Vec<RawTable>> {
    let opts = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path)
        .read_only(true);
    let mut conn = sqlx::SqliteConnection::connect_with(&opts)
        .await
        .map_err(|e| NexusError::validation(format!("no se pudo abrir el SQLite: {e}")))?;
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name",
    )
    .fetch_all(&mut conn)
    .await
    .map_err(internal)?;
    let mut tables = Vec::new();
    for name in names {
        let q = quote_ident(&name);
        let cols = sqlx::query(&format!("PRAGMA table_info({q})"))
            .fetch_all(&mut conn)
            .await
            .map_err(internal)?;
        let columns: Vec<RawColumn> = cols
            .iter()
            .map(|r| RawColumn {
                name: r.try_get::<String, _>("name").unwrap_or_default(),
                ty: r.try_get::<String, _>("type").unwrap_or_default(),
                pk: r.try_get::<i64, _>("pk").unwrap_or(0) > 0,
            })
            .filter(|c| !c.name.trim().is_empty())
            .collect();
        if columns.is_empty() {
            continue;
        }
        let fk_rows = sqlx::query(&format!("PRAGMA foreign_key_list({q})"))
            .fetch_all(&mut conn)
            .await
            .map_err(internal)?;
        let fks: Vec<RawFk> = fk_rows
            .iter()
            .map(|r| RawFk {
                column: r.try_get::<String, _>("from").unwrap_or_default(),
                parent: r.try_get::<String, _>("table").unwrap_or_default(),
                parent_column: r.try_get::<String, _>("to").unwrap_or_default(),
            })
            .filter(|fk| !fk.column.trim().is_empty() && !fk.parent.trim().is_empty())
            .collect();
        let data = sqlx::query(&format!("SELECT * FROM {q} LIMIT {}", MAX_IMPORT_ROWS + 1))
            .fetch_all(&mut conn)
            .await
            .map_err(internal)?;
        if data.len() > MAX_IMPORT_ROWS {
            return Err(NexusError::LimitExceeded(format!(
                "«{name}» supera {MAX_IMPORT_ROWS} filas"
            )));
        }
        let mut rows = Vec::with_capacity(data.len());
        for r in &data {
            let mut row = Vec::with_capacity(columns.len());
            for i in 0..columns.len() {
                let raw = r.try_get_raw(i).map_err(internal)?;
                let ty = raw.type_info().name().to_string();
                let v = match ty.as_str() {
                    "INTEGER" => RawValue::Int(r.try_get(i).map_err(internal)?),
                    "REAL" => RawValue::Real(r.try_get(i).map_err(internal)?),
                    "TEXT" => RawValue::Text(r.try_get(i).map_err(internal)?),
                    _ => RawValue::Null,
                };
                row.push(v);
            }
            rows.push(row);
        }
        tables.push(RawTable {
            name,
            columns,
            fks,
            rows,
        });
    }
    conn.close().await.map_err(internal)?;
    Ok(tables)
}

// ---------------------------------------------------------------------------
// Conversión de tablas crudas (SQL o SQLite) a estructura de base
// ---------------------------------------------------------------------------

fn map_type(ty: &str) -> (DbFieldKind, Option<DbFieldConfig>) {
    let u = ty.to_uppercase();
    if u.contains("DATETIME") || u.contains("TIMESTAMP") {
        (DbFieldKind::Datetime, None)
    } else if u.contains("DATE") {
        (DbFieldKind::Date, None)
    } else if u.contains("BOOL") {
        (DbFieldKind::Checkbox, None)
    } else if u.contains("INT") {
        (DbFieldKind::Integer, None)
    } else if u.contains("REAL")
        || u.contains("FLOA")
        || u.contains("DOUB")
        || u.contains("NUM")
        || u.contains("DEC")
    {
        (DbFieldKind::Decimal, None)
    } else if u == "TEXT" {
        (DbFieldKind::LongText, None)
    } else {
        (DbFieldKind::Text, None)
    }
}

fn raw_key(v: &RawValue) -> Option<String> {
    match v {
        RawValue::Null => None,
        RawValue::Int(i) => Some(i.to_string()),
        RawValue::Real(f) => Some(f.to_string()),
        RawValue::Text(s) => Some(s.clone()),
        RawValue::Bool(b) => Some((*b as i64).to_string()),
    }
}

fn raw_to_json(v: &RawValue, kind: DbFieldKind) -> Option<Value> {
    use serde_json::json;
    match (v, kind) {
        (RawValue::Null, _) => None,
        (RawValue::Bool(b), DbFieldKind::Checkbox) => Some(json!(b)),
        (RawValue::Int(i), DbFieldKind::Checkbox) => Some(json!(*i != 0)),
        (RawValue::Int(i), DbFieldKind::Integer) => Some(json!(i)),
        (RawValue::Int(i), DbFieldKind::Decimal) => Some(json!(*i as f64)),
        (RawValue::Real(f), DbFieldKind::Decimal) => Some(json!(f)),
        (RawValue::Real(f), DbFieldKind::Integer) if f.fract() == 0.0 => Some(json!(*f as i64)),
        (RawValue::Text(s), DbFieldKind::Integer) => s.trim().parse::<i64>().ok().map(|i| json!(i)),
        (RawValue::Text(s), DbFieldKind::Decimal) => s.trim().parse::<f64>().ok().map(|f| json!(f)),
        (RawValue::Text(s), DbFieldKind::Checkbox) => Some(json!(matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "sí" | "si"
        ))),
        (RawValue::Text(s), _) => Some(json!(s)),
        (RawValue::Int(i), _) => Some(json!(i.to_string())),
        (RawValue::Real(f), _) => Some(json!(f.to_string())),
        (RawValue::Bool(b), _) => Some(json!(b.to_string())),
    }
}

/// Convierte tablas crudas en una estructura de base: las claves foráneas pasan a
/// relaciones (por título del registro padre) y la primera columna es el título.
pub fn blueprint_from_raw(name: &str, raw: &[RawTable]) -> Result<DbTemplate> {
    if raw.len() > MAX_TABLES {
        return Err(NexusError::LimitExceeded(format!(
            "máximo {MAX_TABLES} tablas por base"
        )));
    }
    let mut keys: HashMap<String, String> = HashMap::new();
    let mut used = HashSet::new();
    for t in raw {
        let mut key = slug(&t.name);
        let mut n = 2;
        while !used.insert(key.clone()) {
            key = format!("{}_{n}", slug(&t.name));
            n += 1;
        }
        keys.insert(t.name.clone(), key);
    }
    let known: HashSet<&str> = raw.iter().map(|t| t.name.as_str()).collect();

    // Padre: índice (tabla, columna) -> valor como texto -> título del registro.
    let mut parent_index: HashMap<(String, String), HashMap<String, String>> = HashMap::new();
    for t in raw {
        for (ci, col) in t.columns.iter().enumerate() {
            let idx = parent_index
                .entry((t.name.clone(), col.name.clone()))
                .or_default();
            let title_col = title_column(t);
            for row in &t.rows {
                let (Some(key), Some(title)) = (
                    raw_key(&row[ci]),
                    title_col.and_then(|tc| raw_key(&row[tc])),
                ) else {
                    continue;
                };
                idx.entry(key).or_insert(title);
            }
        }
    }

    let mut out_tables = Vec::new();
    for t in raw {
        let fk_cols: HashSet<String> = t
            .fks
            .iter()
            .filter(|f| known.contains(f.parent.as_str()))
            .map(|f| f.column.clone())
            .collect();
        let mut simple: Vec<usize> = (0..t.columns.len())
            .filter(|&i| !fk_cols.contains(&t.columns[i].name) && !t.columns[i].pk)
            .collect();
        if simple.is_empty() {
            simple = (0..t.columns.len())
                .filter(|&i| !fk_cols.contains(&t.columns[i].name))
                .collect();
        }
        if simple.is_empty() {
            simple = (0..t.columns.len()).collect();
        }
        let mut fields = Vec::new();
        let mut names: HashSet<String> = HashSet::new();
        for &i in &simple {
            let col = &t.columns[i];
            let (kind, _) = map_type(&col.ty);
            names.insert(col.name.clone());
            fields.push(DbTemplateField {
                name: col.name.clone(),
                kind,
                config: DbFieldConfig::default(),
                relation_to: None,
            });
        }
        let mut rel_fk: Vec<(usize, &RawFk, String)> = Vec::new();
        for fk in &t.fks {
            if !known.contains(fk.parent.as_str()) {
                continue;
            }
            let Some(child_idx) = t.columns.iter().position(|c| c.name == fk.column) else {
                continue;
            };
            let mut rname = clean_relation_name(&fk.column);
            while names.contains(&rname) {
                rname.push_str(" (relación)");
            }
            names.insert(rname.clone());
            fields.push(DbTemplateField {
                name: rname.clone(),
                kind: DbFieldKind::Relation,
                config: DbFieldConfig {
                    cardinality: Some(DbCardinality::ManyToMany),
                    ..Default::default()
                },
                relation_to: Some(keys[&fk.parent].clone()),
            });
            rel_fk.push((child_idx, fk, rname.clone()));
        }
        if fields.len() > MAX_FIELDS_PER_TABLE {
            return Err(NexusError::LimitExceeded(format!(
                "«{}»: máximo {MAX_FIELDS_PER_TABLE} campos",
                t.name
            )));
        }

        let mut samples = Vec::new();
        for row in &t.rows {
            let mut rec = Map::new();
            for &i in &simple {
                let col = &t.columns[i];
                let (kind, _) = map_type(&col.ty);
                if let Some(v) = raw_to_json(&row[i], kind) {
                    rec.insert(col.name.clone(), v);
                }
            }
            for (child_idx, fk, rname) in &rel_fk {
                let Some(key) = raw_key(&row[*child_idx]) else {
                    continue;
                };
                let parent_col = if fk.parent_column.is_empty() {
                    raw.iter()
                        .find(|p| p.name == fk.parent)
                        .and_then(|p| p.columns.iter().find(|c| c.pk).or(p.columns.first()))
                        .map(|c| c.name.clone())
                        .unwrap_or_default()
                } else {
                    fk.parent_column.clone()
                };
                if let Some(title) = parent_index
                    .get(&(fk.parent.clone(), parent_col))
                    .and_then(|m| m.get(&key))
                {
                    rec.insert(
                        rname.clone(),
                        Value::Array(vec![Value::String(title.clone())]),
                    );
                }
            }
            samples.push(rec);
        }

        // La primera columna del campo se usa como título: debe tener valor en los ejemplos.
        if fields
            .first()
            .is_some_and(|f| f.kind == DbFieldKind::Relation)
        {
            return Err(NexusError::validation(format!(
                "«{}» no tiene columna de texto para usar de título",
                t.name
            )));
        }
        out_tables.push(DbTemplateTable {
            key: keys[&t.name].clone(),
            name: t.name.clone(),
            description: "Importada".into(),
            icon: "database".into(),
            color: "blue".into(),
            fields,
            sample_records: samples,
            views: Vec::new(),
        });
    }

    Ok(DbTemplate {
        id: String::new(),
        name: name.to_string(),
        description: "Base importada".into(),
        icon: "database".into(),
        color: "blue".into(),
        tables: out_tables,
    })
}

fn title_column(t: &RawTable) -> Option<usize> {
    let fk: HashSet<&str> = t.fks.iter().map(|f| f.column.as_str()).collect();
    t.columns
        .iter()
        .position(|c| !c.pk && !fk.contains(c.name.as_str()))
        .or_else(|| t.columns.iter().position(|c| !fk.contains(c.name.as_str())))
        .or(if t.columns.is_empty() { None } else { Some(0) })
}

fn clean_relation_name(col: &str) -> String {
    let lower = col.to_lowercase();
    let base = lower
        .strip_suffix("_id")
        .or_else(|| lower.strip_suffix("id"))
        .filter(|b| !b.is_empty())
        .map(|b| b.trim_end_matches('_').to_string())
        .unwrap_or_else(|| col.to_string());
    let mut chars = base.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => col.to_string(),
    }
}

/// Carga una estructura desde un dump SQL (texto) o un archivo SQLite (bytes).
pub async fn structure_from_sql(content: &str, name: &str) -> Result<DbTemplate> {
    let raw = parse_sql_dump(content)?;
    blueprint_from_raw(name, &raw)
}

pub async fn structure_from_sqlite(bytes: &[u8], name: &str) -> Result<DbTemplate> {
    let raw = parse_sqlite_bytes(bytes).await?;
    blueprint_from_raw(name, &raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_dump_maps_foreign_keys_to_relations() {
        let sql = r#"
            -- dump de ejemplo
            CREATE TABLE autores (id INTEGER PRIMARY KEY, nombre TEXT NOT NULL);
            CREATE TABLE "libros" (
                id INTEGER PRIMARY KEY,
                titulo TEXT,
                paginas INTEGER,
                autor_id INTEGER REFERENCES autores(id)
            );
            INSERT INTO autores (id, nombre) VALUES (1, 'Ursula ''K'' Le Guin'), (2, 'Frank Herbert');
            INSERT INTO libros VALUES (10, 'La mano izquierda', 304, 1), (11, 'Dune', 688, 2);
            CREATE INDEX idx ON libros(titulo);
        "#;
        let t = structure_from_sql_sync(sql);
        assert_eq!(t.tables.len(), 2);
        let libros = t.tables.iter().find(|t| t.key == "libros").unwrap();
        assert_eq!(libros.fields[0].name, "titulo");
        let rel = libros
            .fields
            .iter()
            .find(|f| f.kind == DbFieldKind::Relation)
            .unwrap();
        assert_eq!(rel.relation_to.as_deref(), Some("autores"));
        assert_eq!(rel.name, "Autor");
        let first = &libros.sample_records[0];
        assert_eq!(
            first.get("Autor"),
            Some(&serde_json::json!(["Ursula 'K' Le Guin"]))
        );
        assert!(validate_blueprint(&t).is_ok());
    }

    #[test]
    fn sql_dump_rejects_expressions_and_empty_dumps() {
        assert!(parse_sql_dump("SELECT 1;").is_err());
        assert!(parse_sql_dump("CREATE TABLE t (a INT); INSERT INTO t VALUES (1 + 2);").is_err());
    }

    #[test]
    fn json_rejects_other_formats() {
        let err = parse_json_structure(r#"{"format":"otra","name":"x","tables":[]}"#).unwrap_err();
        assert!(matches!(err, NexusError::Validation(_)));
    }

    #[tokio::test]
    async fn export_blueprint_sql_and_sqlite_roundtrip() {
        let mut record = Map::new();
        record.insert("nombre".into(), json!("Ursula 'K' Le Guin"));
        record.insert("paginas".into(), json!(304));
        let t = DbTemplate {
            id: "base-1".into(),
            name: "Biblioteca".into(),
            description: String::new(),
            icon: "database".into(),
            color: "blue".into(),
            tables: vec![DbTemplateTable {
                key: "autores".into(),
                name: "autores".into(),
                description: String::new(),
                icon: "database".into(),
                color: "blue".into(),
                fields: vec![
                    DbTemplateField {
                        name: "nombre".into(),
                        kind: DbFieldKind::Text,
                        config: DbFieldConfig::default(),
                        relation_to: None,
                    },
                    DbTemplateField {
                        name: "paginas".into(),
                        kind: DbFieldKind::Integer,
                        config: DbFieldConfig::default(),
                        relation_to: None,
                    },
                ],
                sample_records: vec![record],
                views: Vec::new(),
            }],
        };
        let sql = export_blueprint_sql(&t).unwrap();
        assert!(sql.contains("CREATE TABLE \"autores\""));
        assert!(sql.contains("INSERT INTO \"autores\""));
        assert!(sql.contains("Ursula ''K'' Le Guin"));
        let raw = parse_sql_dump(&sql).unwrap();
        assert_eq!(raw.len(), 1);
        assert_eq!(raw[0].rows.len(), 1);
        let bytes = export_blueprint_sqlite(&t).await.unwrap();
        assert!(bytes.starts_with(b"SQLite format 3\0"));
    }

    fn structure_from_sql_sync(sql: &str) -> DbTemplate {
        let raw = parse_sql_dump(sql).unwrap();
        blueprint_from_raw("Biblioteca", &raw).unwrap()
    }
}
