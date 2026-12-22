//! Conexión por URL a bases de datos externas (SQLite, PostgreSQL, MySQL/MariaDB).
//! La conexión es de solo lectura: se copia el esquema y los datos a una base nueva
//! de NEXUS con el mismo flujo que la importación. La URL y la contraseña no se
//! guardan, no se registran en actividad y no se devuelven en las respuestas.

use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use nexus_core::{DbBaseDetail, NexusError, Result};
use serde_json::Value;
use sqlx::mysql::MySqlConnectOptions;
use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection, Row};

use crate::database_transfer::{
    blueprint_from_raw, read_sqlite_file, RawColumn, RawFk, RawTable, RawValue,
};
use crate::databases::{DatabaseService, MAX_IMPORT_ROWS};

const MAX_URL_LEN: usize = 2048;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalEngine {
    Sqlite,
    Postgres,
    Mysql,
}

impl ExternalEngine {
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim() {
            "sqlite" => Ok(Self::Sqlite),
            "postgres" => Ok(Self::Postgres),
            "mysql" => Ok(Self::Mysql),
            other => Err(NexusError::validation(format!(
                "tipo de base no soportado: {other} (usa sqlite, postgres o mysql)"
            ))),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sqlite => "SQLite",
            Self::Postgres => "PostgreSQL",
            Self::Mysql => "MySQL / MariaDB",
        }
    }

    fn schemes(self) -> &'static [&'static str] {
        match self {
            Self::Sqlite => &["sqlite"],
            Self::Postgres => &["postgres", "postgresql"],
            Self::Mysql => &["mysql", "mariadb"],
        }
    }
}

/// Valida el formato de la URL según el tipo de base y devuelve la URL sin espacios.
pub fn validate_url(engine: ExternalEngine, raw: &str) -> Result<String> {
    let url = raw.trim();
    if url.is_empty() {
        return Err(NexusError::validation("introduce la URL de conexión"));
    }
    if url.len() > MAX_URL_LEN {
        return Err(NexusError::LimitExceeded(
            "la URL supera los 2048 caracteres".into(),
        ));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(NexusError::validation(
            "la URL no puede contener espacios ni saltos de línea (codifica los caracteres especiales)",
        ));
    }
    let (scheme, rest) = url.split_once("://").ok_or_else(|| {
        NexusError::validation(format!(
            "la URL de {} debe empezar por {}://",
            engine.label(),
            engine.schemes()[0]
        ))
    })?;
    if !engine
        .schemes()
        .contains(&scheme.to_ascii_lowercase().as_str())
    {
        return Err(NexusError::validation(format!(
            "el esquema «{scheme}» no corresponde a {} (usa {})",
            engine.label(),
            engine.schemes().join(" o ")
        )));
    }
    match engine {
        ExternalEngine::Sqlite => {
            sqlite_path(rest)?;
        }
        ExternalEngine::Postgres | ExternalEngine::Mysql => {
            network_parts(rest)?;
            parse_options(engine, url)?;
        }
    }
    Ok(url.to_string())
}

fn sqlite_path(rest: &str) -> Result<PathBuf> {
    let path = rest.split('?').next().unwrap_or("");
    if path.is_empty() || path == ":memory:" {
        return Err(NexusError::validation(
            "indica la ruta de un archivo SQLite existente, p. ej. sqlite:///ruta/base.db",
        ));
    }
    let p = PathBuf::from(path);
    if !p.is_file() {
        return Err(NexusError::validation(format!(
            "no existe el archivo SQLite «{path}»"
        )));
    }
    Ok(p)
}

/// Divide `usuario:clave@servidor:puerto/base?params` en servidor y base, validándolos.
fn network_parts(rest: &str) -> Result<(String, Option<u16>, String)> {
    let after_cred = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
    let (authority, path) = after_cred.split_once('/').unwrap_or((after_cred, ""));
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => {
            let port: u16 = p.parse().ok().filter(|p| *p != 0).ok_or_else(|| {
                NexusError::validation("el puerto debe ser un número entre 1 y 65535")
            })?;
            (h, Some(port))
        }
        None => (authority, None),
    };
    if host.trim().is_empty() {
        return Err(NexusError::validation(
            "la URL debe incluir el servidor (host)",
        ));
    }
    let database = path
        .split('?')
        .next()
        .unwrap_or("")
        .trim_matches('/')
        .to_string();
    if database.is_empty() {
        return Err(NexusError::validation(
            "la URL debe indicar el nombre de la base después del servidor, p. ej. /mibase",
        ));
    }
    Ok((host.to_string(), port, database))
}

fn normalized_for_parse(engine: ExternalEngine, url: &str) -> String {
    match engine {
        ExternalEngine::Mysql => match url.split_once("://") {
            Some((_, rest)) => format!("mysql://{rest}"),
            None => url.to_string(),
        },
        _ => url.to_string(),
    }
}

fn parse_options(engine: ExternalEngine, url: &str) -> Result<()> {
    let parsed = normalized_for_parse(engine, url);
    let ok = match engine {
        ExternalEngine::Postgres => PgConnectOptions::from_str(&parsed).is_ok(),
        ExternalEngine::Mysql => MySqlConnectOptions::from_str(&parsed).is_ok(),
        ExternalEngine::Sqlite => true,
    };
    if ok {
        Ok(())
    } else {
        Err(NexusError::validation(format!(
            "URL de {} no válida: usa el formato {}",
            engine.label(),
            placeholder(engine)
        )))
    }
}

/// Ejemplo de URL para mostrar en la interfaz y en los mensajes de error.
pub fn placeholder(engine: ExternalEngine) -> &'static str {
    match engine {
        ExternalEngine::Sqlite => "sqlite:///ruta/a/base.db",
        ExternalEngine::Postgres => "postgres://usuario:clave@servidor:5432/base",
        ExternalEngine::Mysql => "mysql://usuario:clave@servidor:3306/base",
    }
}

/// Nombre por defecto de la base importada (sin credenciales).
pub fn default_name(engine: ExternalEngine, url: &str) -> String {
    let rest = url.split_once("://").map_or("", |(_, r)| r);
    match engine {
        ExternalEngine::Sqlite => sqlite_path(rest)
            .ok()
            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Base SQLite".into()),
        ExternalEngine::Postgres | ExternalEngine::Mysql => network_parts(rest)
            .map(|(_, _, db)| db)
            .unwrap_or_else(|_| engine.label().into()),
    }
}

/// Sustituye la contraseña de la URL por «****» en un texto (p. ej. un error de driver).
pub fn redact_secret(message: &str, url: &str) -> String {
    let password = url
        .split_once("://")
        .and_then(|(_, rest)| rest.rsplit_once('@'))
        .and_then(|(cred, _)| cred.split_once(':'))
        .map(|(_, pw)| pw)
        .filter(|pw| !pw.is_empty());
    match password {
        Some(pw) => message.replace(pw, "****"),
        None => message.to_string(),
    }
}

fn connect_error(url: &str, e: impl std::fmt::Display) -> NexusError {
    NexusError::Database(format!(
        "no se pudo conectar: {}",
        redact_secret(&e.to_string(), url)
    ))
}

fn read_error(url: &str, e: impl std::fmt::Display) -> NexusError {
    NexusError::Database(format!(
        "no se pudo leer el esquema: {}",
        redact_secret(&e.to_string(), url)
    ))
}

/// Lee tablas, columnas, claves foráneas y filas de la base externa (solo lectura).
pub async fn read_external_tables(engine: ExternalEngine, raw_url: &str) -> Result<Vec<RawTable>> {
    let url = validate_url(engine, raw_url)?;
    match engine {
        ExternalEngine::Sqlite => {
            let path = sqlite_path(url.split_once("://").map_or("", |(_, r)| r))?;
            read_sqlite_file(&path).await
        }
        ExternalEngine::Postgres => read_postgres(&url).await,
        ExternalEngine::Mysql => read_mysql(&url).await,
    }
}

async fn read_postgres(url: &str) -> Result<Vec<RawTable>> {
    let opts = PgConnectOptions::from_str(url).map_err(|e| connect_error(url, e))?;
    let mut conn = tokio::time::timeout(CONNECT_TIMEOUT, sqlx::PgConnection::connect_with(&opts))
        .await
        .map_err(|_| connect_error(url, "tiempo de espera agotado"))?
        .map_err(|e| connect_error(url, e))?;

    let names: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables \
         WHERE table_schema = current_schema() AND table_type = 'BASE TABLE' ORDER BY table_name",
    )
    .fetch_all(&mut conn)
    .await
    .map_err(|e| read_error(url, e))?;

    let mut tables = Vec::with_capacity(names.len());
    for name in names {
        let cols = sqlx::query(
            "SELECT a.attname::text AS name, format_type(a.atttypid, a.atttypmod) AS ty, \
             EXISTS (SELECT 1 FROM pg_index i WHERE i.indrelid = a.attrelid AND i.indisprimary \
             AND a.attnum = ANY(i.indkey)) AS pk \
             FROM pg_attribute a \
             WHERE a.attrelid = (SELECT c.oid FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = current_schema() AND c.relname = $1) \
             AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum",
        )
        .bind(&name)
        .fetch_all(&mut conn)
        .await
        .map_err(|e| read_error(url, e))?;
        let columns: Vec<RawColumn> = cols
            .iter()
            .map(|r| RawColumn {
                name: r.try_get::<String, _>("name").unwrap_or_default(),
                ty: r.try_get::<String, _>("ty").unwrap_or_default(),
                pk: r.try_get::<bool, _>("pk").unwrap_or(false),
            })
            .collect();

        let fk_rows = sqlx::query(
            "SELECT kcu.column_name::text AS column_name, ccu.table_name::text AS parent, \
             ccu.column_name::text AS parent_column \
             FROM information_schema.table_constraints tc \
             JOIN information_schema.key_column_usage kcu \
               ON tc.constraint_name = kcu.constraint_name AND tc.table_schema = kcu.table_schema \
             JOIN information_schema.constraint_column_usage ccu \
               ON ccu.constraint_name = tc.constraint_name AND ccu.table_schema = tc.table_schema \
             WHERE tc.constraint_type = 'FOREIGN KEY' AND tc.table_schema = current_schema() \
               AND tc.table_name = $1",
        )
        .bind(&name)
        .fetch_all(&mut conn)
        .await
        .map_err(|e| read_error(url, e))?;
        let fks = fk_rows
            .iter()
            .map(|r| RawFk {
                column: r.try_get::<String, _>("column_name").unwrap_or_default(),
                parent: r.try_get::<String, _>("parent").unwrap_or_default(),
                parent_column: r.try_get::<String, _>("parent_column").unwrap_or_default(),
            })
            .collect();

        let sql = format!(
            "SELECT row_to_json(t)::text FROM (SELECT * FROM {} LIMIT {}) t",
            pg_ident(&name),
            MAX_IMPORT_ROWS + 1
        );
        let lines: Vec<String> = sqlx::query_scalar(&sql)
            .fetch_all(&mut conn)
            .await
            .map_err(|e| read_error(url, e))?;
        let rows = json_rows(&columns, &lines, &name)?;
        tables.push(RawTable {
            name,
            columns,
            fks,
            rows,
        });
    }
    conn.close().await.map_err(|e| read_error(url, e))?;
    Ok(tables)
}

async fn read_mysql(url: &str) -> Result<Vec<RawTable>> {
    let parsed = normalized_for_parse(ExternalEngine::Mysql, url);
    let opts = MySqlConnectOptions::from_str(&parsed).map_err(|e| connect_error(url, e))?;
    let mut conn =
        tokio::time::timeout(CONNECT_TIMEOUT, sqlx::MySqlConnection::connect_with(&opts))
            .await
            .map_err(|_| connect_error(url, "tiempo de espera agotado"))?
            .map_err(|e| connect_error(url, e))?;

    let names: Vec<String> = sqlx::query_scalar(
        "SELECT CAST(table_name AS CHAR) FROM information_schema.tables \
         WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE' ORDER BY table_name",
    )
    .fetch_all(&mut conn)
    .await
    .map_err(|e| read_error(url, e))?;

    let mut tables = Vec::with_capacity(names.len());
    for name in names {
        let cols = sqlx::query(
            "SELECT CAST(column_name AS CHAR), CAST(column_type AS CHAR), CAST(column_key AS CHAR) \
             FROM information_schema.columns \
             WHERE table_schema = DATABASE() AND table_name = ? ORDER BY ordinal_position",
        )
        .bind(&name)
        .fetch_all(&mut conn)
        .await
        .map_err(|e| read_error(url, e))?;
        let columns: Vec<RawColumn> = cols
            .iter()
            .map(|r| RawColumn {
                name: r.try_get::<String, _>(0).unwrap_or_default(),
                ty: r.try_get::<String, _>(1).unwrap_or_default(),
                pk: r.try_get::<String, _>(2).unwrap_or_default() == "PRI",
            })
            .collect();

        let fk_rows = sqlx::query(
            "SELECT CAST(column_name AS CHAR), CAST(referenced_table_name AS CHAR), \
             CAST(referenced_column_name AS CHAR) FROM information_schema.key_column_usage \
             WHERE table_schema = DATABASE() AND table_name = ? AND referenced_table_name IS NOT NULL",
        )
        .bind(&name)
        .fetch_all(&mut conn)
        .await
        .map_err(|e| read_error(url, e))?;
        let fks = fk_rows
            .iter()
            .map(|r| RawFk {
                column: r.try_get::<String, _>(0).unwrap_or_default(),
                parent: r.try_get::<String, _>(1).unwrap_or_default(),
                parent_column: r.try_get::<String, _>(2).unwrap_or_default(),
            })
            .collect();

        let pairs: Vec<String> = columns
            .iter()
            .map(|c| format!("{}, {}", mysql_str(&c.name), mysql_ident(&c.name)))
            .collect();
        let sql = format!(
            "SELECT CAST(JSON_OBJECT({}) AS CHAR) FROM {} LIMIT {}",
            pairs.join(", "),
            mysql_ident(&name),
            MAX_IMPORT_ROWS + 1
        );
        let lines: Vec<String> = if columns.is_empty() {
            Vec::new()
        } else {
            sqlx::query_scalar(&sql)
                .fetch_all(&mut conn)
                .await
                .map_err(|e| read_error(url, e))?
        };
        let rows = json_rows(&columns, &lines, &name)?;
        tables.push(RawTable {
            name,
            columns,
            fks,
            rows,
        });
    }
    conn.close().await.map_err(|e| read_error(url, e))?;
    Ok(tables)
}

fn pg_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn mysql_ident(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

fn mysql_str(name: &str) -> String {
    format!("'{}'", name.replace('\\', "\\\\").replace('\'', "''"))
}

fn json_rows(columns: &[RawColumn], lines: &[String], table: &str) -> Result<Vec<Vec<RawValue>>> {
    if lines.len() > MAX_IMPORT_ROWS {
        return Err(NexusError::LimitExceeded(format!(
            "«{table}» supera {MAX_IMPORT_ROWS} filas"
        )));
    }
    lines
        .iter()
        .map(|line| {
            let v: Value = serde_json::from_str(line)
                .map_err(|e| NexusError::Database(format!("fila no válida en «{table}»: {e}")))?;
            Ok(columns
                .iter()
                .map(|c| json_value(v.get(&c.name).unwrap_or(&Value::Null)))
                .collect())
        })
        .collect()
}

fn json_value(v: &Value) -> RawValue {
    match v {
        Value::Null => RawValue::Null,
        Value::Bool(b) => RawValue::Bool(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => RawValue::Int(i),
            None => RawValue::Real(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => RawValue::Text(s.clone()),
        other => RawValue::Text(other.to_string()),
    }
}

impl DatabaseService {
    /// Conecta a una base externa por URL y la importa como base nueva de NEXUS.
    pub async fn connect_url(
        &self,
        engine: &str,
        url: &str,
        name: Option<&str>,
        actor: &str,
    ) -> Result<DbBaseDetail> {
        let engine = ExternalEngine::parse(engine)?;
        let url = validate_url(engine, url)?;
        let raw = read_external_tables(engine, &url).await?;
        if raw.is_empty() {
            return Err(NexusError::validation("la base no contiene tablas"));
        }
        let base_name = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| default_name(engine, &url));
        let blueprint = blueprint_from_raw(&base_name, &raw)?;
        self.import_structure(blueprint, Some(&base_name), actor)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida_url_postgres() {
        assert!(validate_url(
            ExternalEngine::Postgres,
            "postgres://u:p@localhost:5432/app"
        )
        .is_ok());
        assert!(validate_url(ExternalEngine::Postgres, "postgresql://u@db.local/app").is_ok());
        assert!(validate_url(ExternalEngine::Postgres, "mysql://u:p@localhost/app").is_err());
        assert!(validate_url(ExternalEngine::Postgres, "postgres://u:p@localhost:5432").is_err());
        assert!(validate_url(ExternalEngine::Postgres, "postgres://u:p@:5432/app").is_err());
        assert!(validate_url(ExternalEngine::Postgres, "postgres://u:p@localhost:0/app").is_err());
        assert!(
            validate_url(ExternalEngine::Postgres, "postgres://u:p@localhost:abc/app").is_err()
        );
    }

    #[test]
    fn valida_url_mysql_y_mariadb() {
        assert!(validate_url(ExternalEngine::Mysql, "mysql://u:p@localhost:3306/app").is_ok());
        assert!(validate_url(ExternalEngine::Mysql, "mariadb://u:p@localhost/app").is_ok());
        assert!(validate_url(ExternalEngine::Mysql, "postgres://u:p@localhost/app").is_err());
        assert!(validate_url(ExternalEngine::Mysql, "mysql://u:p@localhost/").is_err());
    }

    #[test]
    fn rechaza_urls_vacias_y_con_espacios() {
        assert!(validate_url(ExternalEngine::Mysql, "   ").is_err());
        assert!(validate_url(ExternalEngine::Postgres, "postgres://u:con espacio@h/app").is_err());
        assert!(validate_url(ExternalEngine::Postgres, "localhost/app").is_err());
    }

    #[test]
    fn sqlite_exige_archivo_existente() {
        assert!(validate_url(ExternalEngine::Sqlite, "sqlite://:memory:").is_err());
        assert!(validate_url(ExternalEngine::Sqlite, "sqlite:///no/existe/base.db").is_err());
        assert!(validate_url(ExternalEngine::Sqlite, "postgres:///tmp/x.db").is_err());
    }

    #[test]
    fn motor_desconocido() {
        assert!(ExternalEngine::parse("oracle").is_err());
        assert_eq!(
            ExternalEngine::parse("mysql").unwrap(),
            ExternalEngine::Mysql
        );
    }

    #[test]
    fn oculta_la_contraseña() {
        let url = "postgres://admin:s3creto@host/app";
        let msg = redact_secret("auth fallida para s3creto", url);
        assert_eq!(msg, "auth fallida para ****");
        assert!(!msg.contains("s3creto"));
        assert_eq!(default_name(ExternalEngine::Postgres, url), "app");
        assert!(!default_name(ExternalEngine::Postgres, url).contains("admin"));
    }
}
