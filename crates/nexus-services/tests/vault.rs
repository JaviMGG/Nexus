//! Tests del gestor de contraseñas: ciclo de bloqueo, cifrado en reposo,
//! CRUD, generador y fortaleza.

use nexus_core::*;
use nexus_db::Db;
use nexus_services::vault::VaultService;
use nexus_services::Services;

const MASTER: &str = "maestra-muy-segura-123";

async fn setup() -> Services {
    Services::new(Db::connect_memory().await.unwrap())
}

fn entry(title: &str, password: &str) -> CreateVaultEntry {
    CreateVaultEntry {
        title: title.into(),
        username: "ada@example.com".into(),
        password: password.into(),
        url: "https://example.com".into(),
        notes: "nota secreta".into(),
        tags: vec!["trabajo".into()],
        favorite: false,
    }
}

#[tokio::test]
async fn setup_lock_and_unlock_cycle() {
    let s = setup().await;
    let st = s.vault.status().await.unwrap();
    assert!(!st.initialized && !st.unlocked);

    let st = s.vault.setup(MASTER).await.unwrap();
    assert!(st.initialized && st.unlocked);
    assert!(matches!(
        s.vault.setup(MASTER).await,
        Err(NexusError::Conflict(_))
    ));

    s.vault.lock().unwrap();
    assert!(!s.vault.status().await.unwrap().unlocked);
    assert!(matches!(
        s.vault.list().await,
        Err(NexusError::VaultLocked(_))
    ));

    let err = s.vault.unlock("maestra-incorrecta").await.unwrap_err();
    assert!(matches!(err, NexusError::Validation(_)));
    assert!(!s.vault.status().await.unwrap().unlocked);

    assert!(s.vault.unlock(MASTER).await.unwrap().unlocked);
}

#[tokio::test]
async fn master_password_must_be_long_enough() {
    let s = setup().await;
    let err = s.vault.setup("corta").await.unwrap_err();
    assert!(matches!(err, NexusError::Validation(_)));
    assert!(!s.vault.status().await.unwrap().initialized);
}

#[tokio::test]
async fn entries_are_encrypted_at_rest() {
    let s = setup().await;
    s.vault.setup(MASTER).await.unwrap();
    let secret = "Pa55w0rd-Ultra-Secreta";
    let created = s
        .vault
        .create(entry("Banco", secret), "user")
        .await
        .unwrap();

    let blobs: Vec<Vec<u8>> = sqlx::query_scalar("SELECT payload FROM vault_entries")
        .fetch_all(&s.db.pool)
        .await
        .unwrap();
    assert_eq!(blobs.len(), 1);
    let needle = secret.as_bytes();
    assert!(!blobs[0].windows(needle.len()).any(|w| w == needle));
    assert!(!blobs[0].windows(b"Banco".len()).any(|w| w == b"Banco"));

    let meta: (Vec<u8>, Vec<u8>) = sqlx::query_as("SELECT salt, verifier FROM vault_meta")
        .fetch_one(&s.db.pool)
        .await
        .unwrap();
    assert!(!meta.1.windows(MASTER.len()).any(|w| w == MASTER.as_bytes()));

    let got = s.vault.get(&created.id).await.unwrap();
    assert_eq!(got.password, secret);
    assert_eq!(got.notes, "nota secreta");
}

#[tokio::test]
async fn crud_list_hides_secrets_and_delete_hides_entry() {
    let s = setup().await;
    s.vault.setup(MASTER).await.unwrap();
    let a = s
        .vault
        .create(entry("Banco", "uno-dos-tres-4"), "user")
        .await
        .unwrap();
    s.vault
        .create(entry("Correo", "otra-clave-5678"), "user")
        .await
        .unwrap();

    let list = s.vault.list().await.unwrap();
    assert_eq!(list.len(), 2);
    assert!(list
        .iter()
        .any(|e| e.title == "Banco" && e.tags == vec!["trabajo".to_string()]));

    let updated = s
        .vault
        .update(
            &a.id,
            UpdateVaultEntry {
                password: Some("nueva-clave-999".into()),
                favorite: Some(true),
                ..Default::default()
            },
            "user",
        )
        .await
        .unwrap();
    assert!(updated.favorite);
    assert_eq!(
        s.vault.get(&a.id).await.unwrap().password,
        "nueva-clave-999"
    );

    s.vault.delete(&a.id, "user").await.unwrap();
    assert_eq!(s.vault.list().await.unwrap().len(), 1);
    assert!(matches!(
        s.vault.get(&a.id).await,
        Err(NexusError::NotFound(_))
    ));

    let activity = nexus_db::repos::activity::list(&s.db, 20, None, None)
        .await
        .unwrap();
    let vault_events: Vec<_> = activity
        .iter()
        .filter(|e| e.entity_type == "vault")
        .collect();
    assert!(vault_events.len() >= 4);
    assert!(vault_events
        .iter()
        .all(|e| !e.summary.contains("nueva-clave") && !e.summary.contains("uno-dos")));
}

#[tokio::test]
async fn invalid_entries_are_rejected() {
    let s = setup().await;
    s.vault.setup(MASTER).await.unwrap();
    let err = s.vault.create(entry("   ", "x"), "user").await.unwrap_err();
    assert!(matches!(err, NexusError::Validation(_)));
    let mut bad_url = entry("Web", "clave");
    bad_url.url = "no es una url".into();
    assert!(matches!(
        s.vault.create(bad_url, "user").await,
        Err(NexusError::Validation(_))
    ));
}

#[test]
fn generator_respects_length_and_classes() {
    let pw = VaultService::generate(&PasswordOptions::default()).unwrap();
    assert_eq!(pw.chars().count(), 20);
    assert!(pw.chars().any(|c| c.is_ascii_lowercase()));
    assert!(pw.chars().any(|c| c.is_ascii_uppercase()));
    assert!(pw.chars().any(|c| c.is_ascii_digit()));
    assert!(pw.chars().any(|c| !c.is_ascii_alphanumeric()));

    let only_digits = PasswordOptions {
        length: 12,
        upper: false,
        lower: false,
        digits: true,
        symbols: false,
    };
    let d = VaultService::generate(&only_digits).unwrap();
    assert!(d.chars().all(|c| c.is_ascii_digit()));
    assert_eq!(d.len(), 12);

    let none = PasswordOptions {
        length: 12,
        upper: false,
        lower: false,
        digits: false,
        symbols: false,
    };
    assert!(matches!(
        VaultService::generate(&none),
        Err(NexusError::Validation(_))
    ));
    let short = PasswordOptions {
        length: 4,
        ..Default::default()
    };
    assert!(matches!(
        VaultService::generate(&short),
        Err(NexusError::Validation(_))
    ));
}

#[test]
fn strength_orders_weak_and_strong_passwords() {
    assert_eq!(VaultService::strength("1234").score, 0);
    assert_eq!(VaultService::strength("aaaaaaaaaaaaaaaa").score, 0);
    let strong = VaultService::strength("T7#kp!Qz9@wLr2vX");
    assert_eq!(strong.score, 4);
    assert!(VaultService::strength("password").score < strong.score);
}
