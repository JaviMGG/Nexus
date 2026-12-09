//! NEXUS Database para agentes. Jerarquía: base de datos (contenedor) → tablas
//! → campos → registros. Las herramientas de lectura listan las bases; las de
//! escritura crean bases, tablas, campos y registros. Los valores se validan en
//! el servicio según el tipo de cada campo; las mutaciones se auditan con actor
//! `agent:<id>`.

use std::sync::Arc;

use nexus_core::{
    CreateDatabase, CreateDbBase, CreateDbField, CreateDbRecord, NexusError, Result, Risk,
    UpdateDbRecord,
};
use serde_json::{json, Value};

use crate::builtins::{define_tool, dto, req_str, schema, val};
use crate::{Tool, ToolContext};

define_tool!(DatabasesRecordsCreate, "databases.records.create", Risk::Write,
    "Crea un registro real en una base de datos personalizada. Consulta antes databases.get para conocer los ids y tipos de campo; los valores se validan según el tipo de cada campo.",
    schema(json!({
        "database_id": { "type": "string" },
        "values": { "type": "object", "description": "mapa id_de_campo → valor; consulta databases.get para conocer los ids y tipos de campo" }
    }), &["database_id", "values"]),
    |args, ctx| {
        let database_id = req_str(&args, "database_id")?;
        let values = args.get("values").and_then(Value::as_object).cloned()
            .ok_or_else(|| NexusError::validation("falta 'values' (objeto)"))?;
        val(ctx.services.databases
            .create_record(&database_id, CreateDbRecord { values }, &ctx.actor())
            .await?)
    }
);

define_tool!(DatabasesRecordsUpdate, "databases.records.update", Risk::Write,
    "Actualiza un registro existente de una base de datos personalizada. Consulta antes databases.get para los ids de campo y databases.records para los ids de registro; los valores se validan según el tipo de cada campo.",
    schema(json!({
        "database_id": { "type": "string" },
        "record_id": { "type": "string" },
        "values": { "type": "object", "description": "solo las claves presentes se reemplazan; null borra el valor" }
    }), &["database_id", "record_id", "values"]),
    |args, ctx| {
        let database_id = req_str(&args, "database_id")?;
        let record_id = req_str(&args, "record_id")?;
        let values = args.get("values").and_then(Value::as_object).cloned()
            .ok_or_else(|| NexusError::validation("falta 'values' (objeto)"))?;
        val(ctx.services.databases
            .update_record(&database_id, &record_id, UpdateDbRecord { values }, &ctx.actor())
            .await?)
    }
);

define_tool!(DatabasesBasesList, "databases.bases.list", Risk::Read,
    "Lista las bases de datos (contenedores de tablas) con su nº de tablas y de registros. Úsalo para conocer los base_id antes de crear tablas.",
    schema(json!({}), &[]),
    |args, ctx| {
        let _ = args;
        val(ctx.services.databases.list_bases().await?)
    }
);

define_tool!(DatabasesBasesCreate, "databases.bases.create", Risk::Write,
    "Crea una base de datos (contenedor, p. ej. «Cine»). Después añade sus tablas con databases.tables.create.",
    schema(json!({
        "name": { "type": "string" },
        "description": { "type": "string" },
        "icon": { "type": "string", "description": "nombre de icono opcional (p. ej. database)" },
        "color": { "type": "string", "description": "gray, blue, green, yellow, orange, red, purple, pink, cyan o teal" }
    }), &["name"]),
    |args, ctx| {
        let data: CreateDbBase = dto(args)?;
        val(ctx.services.databases.create_base(data, &ctx.actor()).await?)
    }
);

define_tool!(DatabasesTablesCreate, "databases.tables.create", Risk::Write,
    "Crea una tabla dentro de una base existente (p. ej. «Actor» o «Película» dentro de «Cine»). Obtén el base_id con databases.bases.list. Luego añade campos con databases.fields.create y registros con databases.records.create.",
    schema(json!({
        "base_id": { "type": "string" },
        "name": { "type": "string" },
        "description": { "type": "string" },
        "icon": { "type": "string" },
        "color": { "type": "string" }
    }), &["base_id", "name"]),
    |args, ctx| {
        let data: CreateDatabase = dto(args)?;
        val(ctx.services.databases.create(data, &ctx.actor()).await?)
    }
);

define_tool!(DatabasesFieldsCreate, "databases.fields.create", Risk::Write,
    "Añade un campo a una tabla. kind: text, long_text, integer, decimal, date, checkbox, select, multiselect, url, email, rating o relation. Para select/multiselect pasa config.options [{id,label,color}]. Para relation pasa config.target_database_id (id de la tabla destino) y config.cardinality (one_to_one, one_to_many o many_to_many).",
    schema(json!({
        "database_id": { "type": "string", "description": "id de la tabla" },
        "name": { "type": "string" },
        "kind": { "type": "string", "enum": ["text", "long_text", "integer", "decimal", "date", "checkbox", "select", "multiselect", "url", "email", "rating", "relation"] },
        "config": { "type": "object" }
    }), &["database_id", "name", "kind"]),
    |args, ctx| {
        let database_id = req_str(&args, "database_id")?;
        let data: CreateDbField = dto(json!({
            "name": args.get("name").cloned().unwrap_or(Value::Null),
            "kind": args.get("kind").cloned().unwrap_or(Value::Null),
            "config": args.get("config").cloned().unwrap_or_else(|| json!({})),
        }))?;
        val(ctx.services.databases.create_field(&database_id, data, &ctx.actor()).await?)
    }
);

pub(crate) fn tools() -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(DatabasesBasesList),
        Arc::new(DatabasesBasesCreate),
        Arc::new(DatabasesTablesCreate),
        Arc::new(DatabasesFieldsCreate),
        Arc::new(DatabasesRecordsCreate),
        Arc::new(DatabasesRecordsUpdate),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate_args;
    use nexus_core::{CreateDatabase, CreateDbField, DbFieldConfig, DbFieldKind, RecordQuery};
    use nexus_db::Db;
    use nexus_services::Services;

    async fn ctx() -> ToolContext {
        ToolContext {
            services: Services::new(Db::connect_memory().await.unwrap()),
            run_id: "run-test".into(),
            agent_id: "executor".into(),
            automation: None,
        }
    }

    async fn base_con_campo_texto(ctx: &ToolContext) -> (String, String) {
        let db = ctx
            .services
            .databases
            .create(
                CreateDatabase {
                    base_id: None,
                    name: "Contactos".into(),
                    description: "base de prueba".into(),
                    icon: "database".into(),
                    color: "blue".into(),
                },
                "user",
            )
            .await
            .unwrap();
        let field = ctx
            .services
            .databases
            .create_field(
                &db.id,
                CreateDbField {
                    name: "Nombre".into(),
                    kind: DbFieldKind::Text,
                    config: DbFieldConfig::default(),
                    position: None,
                },
                "user",
            )
            .await
            .unwrap();
        (db.id, field.id)
    }

    fn tool(name: &str) -> Arc<dyn Tool> {
        tools().into_iter().find(|t| t.spec().name == name).unwrap()
    }

    #[tokio::test]
    async fn crear_registro_y_consultarlo() {
        let ctx = ctx().await;
        let (db_id, field_id) = base_con_campo_texto(&ctx).await;
        let create = tool("databases.records.create");
        let args = json!({"database_id": db_id, "values": { field_id.clone(): "Ada" }});
        validate_args(&create.spec(), &args).unwrap();
        let created = create.execute(args, &ctx).await.unwrap();
        assert_eq!(created["values"][&field_id], "Ada");

        let page = ctx
            .services
            .databases
            .query_records(&db_id, RecordQuery::default())
            .await
            .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.records[0].id, created["id"].as_str().unwrap());
        assert_eq!(page.records[0].values.get(&field_id), Some(&json!("Ada")));
    }

    #[tokio::test]
    async fn actualizar_registro_cambia_el_valor() {
        let ctx = ctx().await;
        let (db_id, field_id) = base_con_campo_texto(&ctx).await;
        let record = ctx
            .services
            .databases
            .create_record(
                &db_id,
                CreateDbRecord {
                    values: [(field_id.clone(), json!("Ada"))].into_iter().collect(),
                },
                "user",
            )
            .await
            .unwrap();

        let update = tool("databases.records.update");
        let args = json!({
            "database_id": db_id,
            "record_id": record.id,
            "values": { field_id.clone(): "Grace" }
        });
        validate_args(&update.spec(), &args).unwrap();
        let updated = update.execute(args, &ctx).await.unwrap();
        assert_eq!(updated["id"], json!(record.id));
        assert_eq!(updated["values"][&field_id], "Grace");

        let page = ctx
            .services
            .databases
            .query_records(&db_id, RecordQuery::default())
            .await
            .unwrap();
        assert_eq!(page.records[0].values.get(&field_id), Some(&json!("Grace")));
    }

    #[tokio::test]
    async fn validate_args_rechaza_argumentos_incompletos() {
        let ctx = ctx().await;
        let create = tool("databases.records.create");
        let update = tool("databases.records.update");

        for spec in [create.spec(), update.spec()] {
            let err = validate_args(&spec, &json!({})).unwrap_err();
            assert!(matches!(err, NexusError::Validation(_)));
            let err = validate_args(&spec, &json!({"database_id": "db"})).unwrap_err();
            assert!(matches!(err, NexusError::Validation(_)));
            let err = validate_args(&spec, &json!({"values": {}})).unwrap_err();
            assert!(matches!(err, NexusError::Validation(_)));
        }

        let err = create
            .execute(json!({"database_id": "db"}), &ctx)
            .await
            .unwrap_err();
        assert!(matches!(err, NexusError::Validation(_)));
        let err = update
            .execute(json!({"database_id": "db", "record_id": "r"}), &ctx)
            .await
            .unwrap_err();
        assert!(matches!(err, NexusError::Validation(_)));
    }

    #[tokio::test]
    async fn crear_base_tabla_y_campo_con_herramientas() {
        let ctx = ctx().await;
        let base = tool("databases.bases.create");
        let args = json!({"name": "Cine"});
        validate_args(&base.spec(), &args).unwrap();
        let base_out = base.execute(args, &ctx).await.unwrap();
        let base_id = base_out["id"].as_str().unwrap().to_string();

        let table = tool("databases.tables.create");
        let args = json!({"base_id": base_id, "name": "Actor"});
        validate_args(&table.spec(), &args).unwrap();
        let table_out = table.execute(args, &ctx).await.unwrap();
        assert_eq!(table_out["base_id"], json!(base_id));
        let table_id = table_out["id"].as_str().unwrap().to_string();

        let field = tool("databases.fields.create");
        let args = json!({"database_id": table_id, "name": "Nombre", "kind": "text"});
        validate_args(&field.spec(), &args).unwrap();
        field.execute(args, &ctx).await.unwrap();

        let list = tool("databases.bases.list")
            .execute(json!({}), &ctx)
            .await
            .unwrap();
        let cine = list
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == json!(base_id))
            .unwrap();
        assert_eq!(cine["table_count"], json!(1));
    }

    #[tokio::test]
    async fn tabla_sin_base_valida_o_rechaza_base_inexistente() {
        let ctx = ctx().await;
        let table = tool("databases.tables.create");
        let err = table
            .execute(json!({"base_id": "no-existe", "name": "Actor"}), &ctx)
            .await
            .unwrap_err();
        assert!(matches!(err, NexusError::NotFound(_)));
        let err = validate_args(&table.spec(), &json!({"name": "Actor"})).unwrap_err();
        assert!(matches!(err, NexusError::Validation(_)));
    }

    #[test]
    fn riesgos_de_las_herramientas_de_bases() {
        let by_name: std::collections::HashMap<String, Risk> = tools()
            .into_iter()
            .map(|t| (t.spec().name, t.risk()))
            .collect();
        assert_eq!(by_name["databases.bases.list"], Risk::Read);
        for name in [
            "databases.bases.create",
            "databases.tables.create",
            "databases.fields.create",
            "databases.records.create",
            "databases.records.update",
        ] {
            assert_eq!(by_name[name], Risk::Write, "{name}");
        }
    }
}
