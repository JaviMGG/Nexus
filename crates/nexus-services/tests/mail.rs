use std::net::TcpListener;

use nexus_core::NexusError;
use nexus_db::Db;
use nexus_services::{MailAccount, Services};

async fn setup() -> Services {
    Services::new(Db::connect_memory().await.unwrap())
}

fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn local_account(imap_port: u16, smtp_port: u16) -> MailAccount {
    MailAccount {
        id: String::new(),
        name: "Prueba".into(),
        imap_host: "127.0.0.1".into(),
        imap_port,
        smtp_host: "127.0.0.1".into(),
        smtp_port,
        username: "ada@example.com".into(),
        use_tls: false,
    }
}

#[tokio::test]
async fn probar_conexion_con_servidores_caidos_devuelve_mensaje_en_espanol() {
    let s = setup().await;
    let saved = s
        .mail
        .save_account(
            local_account(closed_port(), closed_port()),
            Some("clave-falsa".into()),
        )
        .await
        .unwrap();

    let result = s.mail.test_account(&saved.id).await.unwrap();

    assert!(!result.ok);
    assert!(
        result
            .message
            .contains("No se pudo entrar a tu bandeja de entrada (IMAP) en 127.0.0.1:"),
        "{}",
        result.message
    );
    assert!(
        result
            .message
            .contains("No se pudo enviar correos (SMTP) en 127.0.0.1:"),
        "{}",
        result.message
    );
    assert!(
        result.message.contains("revisa el servidor y el puerto"),
        "{}",
        result.message
    );
    assert!(!result.message.contains("interno"), "{}", result.message);
    assert!(
        !result.message.contains("clave-falsa"),
        "{}",
        result.message
    );
}

#[tokio::test]
async fn probar_conexion_sin_contrasena_es_error_de_validacion() {
    let s = setup().await;
    let saved = s
        .mail
        .save_account(local_account(closed_port(), closed_port()), None)
        .await
        .unwrap();

    let err = s.mail.test_account(&saved.id).await.unwrap_err();

    assert!(matches!(err, NexusError::Validation(_)));
    assert!(err.to_string().contains("no tiene contraseña"));
}
