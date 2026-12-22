//! Conexión por URL a bases externas: validación por tipo y flujo real con SQLite en fichero temporal.

use nexus_core::{new_id, NexusError};
use nexus_db::Db;
use nexus_services::db_connect::{redact_secret, validate_url, ExternalEngine};
use nexus_services::Services;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Executor};

async fn setup() -> Services {
    Services::new(Db::connect_memory().await.unwrap())
}

fn temp_sqlite(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("nexus-connect-{name}-{}.sqlite", new_id()))
}

async fn create_sample(path: &std::path::Path) {
    let mut conn = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .connect()
        .await
        .unwrap();
    conn.execute(
        "CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT, author_id INTEGER REFERENCES authors(id));
         INSERT INTO authors (id, name) VALUES (1, 'Ana'), (2, 'Luis');
         INSERT INTO books (id, title, author_id) VALUES (10, 'Libro uno', 1);",
    )
    .await
    .unwrap();
}

#[test]
fn valida_urls_postgres() {
    let e = ExternalEngine::Postgres;
    assert!(validate_url(e, "postgres://usuario:clave@localhost:5432/app").is_ok());
    assert!(validate_url(e, "postgresql://usuario@db.interno/app?sslmode=require").is_ok());
    assert!(validate_url(e, "mysql://usuario:clave@localhost/app").is_err());
    assert!(validate_url(e, "postgres://usuario:clave@localhost:5432").is_err());
    assert!(validate_url(e, "postgres://usuario:clave@localhost:99999/app").is_err());
}

#[test]
fn valida_urls_mysql_mariadb() {
    let e = ExternalEngine::Mysql;
    assert!(validate_url(e, "mysql://usuario:clave@localhost:3306/app").is_ok());
    assert!(validate_url(e, "mariadb://usuario:clave@localhost/app").is_ok());
    assert!(validate_url(e, "postgres://usuario:clave@localhost/app").is_err());
    assert!(validate_url(e, "mysql://usuario:clave@/app").is_err());
    assert!(validate_url(e, "mysql://usuario:clave@localhost/").is_err());
}

#[test]
fn valida_urls_sqlite() {
    let path = temp_sqlite("valida");
    std::fs::write(&path, b"").unwrap();
    let url = format!("sqlite://{}", path.display());
    assert!(validate_url(ExternalEngine::Sqlite, &url).is_ok());
    assert!(validate_url(ExternalEngine::Sqlite, "sqlite://:memory:").is_err());
    assert!(validate_url(ExternalEngine::Sqlite, "mysql:///tmp/x.db").is_err());
    assert!(validate_url(ExternalEngine::Sqlite, "sqlite:///no/existe/base.db").is_err());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn rechaza_formatos_invalidos_y_motores_desconocidos() {
    assert!(validate_url(ExternalEngine::Postgres, "   ").is_err());
    assert!(validate_url(ExternalEngine::Postgres, "localhost/app").is_err());
    assert!(validate_url(ExternalEngine::Postgres, "postgres://u:con espacio@h/app").is_err());
    assert!(ExternalEngine::parse("oracle").is_err());
    assert!(ExternalEngine::parse("mysql").is_ok());
}

#[test]
fn enmascara_la_contraseña_en_mensajes() {
    let url = "postgres://admin:s3creto@127.0.0.1:1/app";
    let msg = redact_secret("error con s3creto", url);
    assert!(!msg.contains("s3creto"));
    assert!(msg.contains("****"));
}

#[tokio::test]
async fn conecta_por_url_a_sqlite_y_importa_la_base() {
    let s = setup().await;
    let path = temp_sqlite("import");
    create_sample(&path).await;
    let url = format!("sqlite://{}", path.display());

    let detail = s
        .databases
        .connect_url("sqlite", &url, Some("Biblioteca externa"), "user")
        .await
        .unwrap();
    assert_eq!(detail.summary.base.name, "Biblioteca externa");
    assert_eq!(detail.tables.len(), 2);
    assert_eq!(detail.summary.record_count, 3);

    let listed = s.databases.list_bases().await.unwrap();
    assert!(listed.iter().any(|b| b.base.id == detail.summary.base.id));

    let books = detail
        .tables
        .iter()
        .find(|t| {
            t.database.name.to_lowercase().contains("book")
                || t.database.name.to_lowercase().contains("libro")
        })
        .expect("tabla de libros importada");
    let full = s.databases.get(&books.database.id).await.unwrap();
    assert!(full.fields.len() >= 2);

    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn sin_nombre_usa_el_nombre_del_fichero() {
    let s = setup().await;
    let path = temp_sqlite("nombre");
    create_sample(&path).await;
    let url = format!("sqlite://{}", path.display());
    let detail = s
        .databases
        .connect_url("sqlite", &url, None, "user")
        .await
        .unwrap();
    assert!(detail.summary.base.name.starts_with("nexus-connect-nombre"));
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn rechaza_tipo_no_soportado_y_url_invalida() {
    let s = setup().await;
    let err = s
        .databases
        .connect_url("oracle", "oracle://u@h/db", None, "user")
        .await
        .unwrap_err();
    assert!(matches!(err, NexusError::Validation(_)));
    let err = s
        .databases
        .connect_url("postgres", "mysql://u@h/db", None, "user")
        .await
        .unwrap_err();
    assert!(matches!(err, NexusError::Validation(_)));
}

#[tokio::test]
async fn error_de_conexion_no_expone_la_contraseña() {
    let s = setup().await;
    let url = "postgres://admin:s3creto@127.0.0.1:1/app";
    let err = s
        .databases
        .connect_url("postgres", url, None, "user")
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(matches!(err, NexusError::Database(_)));
    assert!(
        !text.contains("s3creto"),
        "la contraseña no debe aparecer: {text}"
    );
}
