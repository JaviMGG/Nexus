//! Gestor de contraseñas (bóveda) con cifrado local.
//!
//! Contraseña maestra → Argon2id (sal aleatoria por bóveda) → clave de 256 bits
//! → XChaCha20-Poly1305 por entrada (nonce aleatorio de 24 bytes). En SQLite solo
//! viajan blobs cifrados. La clave vive en memoria mientras la bóveda está
//! desbloqueada (`Zeroizing`) y se descarta tras un periodo de inactividad.
//! Las altas, ediciones y borrados se auditan sin ningún valor sensible.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use argon2::Argon2;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use nexus_core::{
    new_id, now_str, CreateVaultEntry, NexusError, PasswordOptions, PasswordStrength, Result,
    UpdateVaultEntry, VaultEntry, VaultEntryView, VaultStatus,
};
use nexus_db::{repos, Db};
use rand::rngs::OsRng;
use rand::seq::SliceRandom;
use rand::RngCore;
use zeroize::Zeroizing;

use crate::validate;

const MIN_MASTER_LEN: usize = 8;
const MAX_MASTER_LEN: usize = 256;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const VERIFIER_PLAIN: &[u8] = b"nexus-vault-v1";
const IDLE_LOCK: Duration = Duration::from_secs(15 * 60);
const SYMBOLS: &str = "!@#$%^&*()-_=+[]{};:,.?";
const MIN_GEN_LEN: usize = 8;
const MAX_GEN_LEN: usize = 128;

type Key = Zeroizing<[u8; 32]>;

struct Session {
    key: Key,
    last_used: Instant,
}

#[derive(Clone)]
pub struct VaultService {
    pub db: Db,
    session: Arc<Mutex<Option<Session>>>,
}

fn internal<E: std::fmt::Display>(e: E) -> NexusError {
    NexusError::Internal(format!("bóveda: {e}"))
}

async fn derive_key(master: &str, salt: &[u8]) -> Result<Key> {
    let master = master.to_string();
    let salt = salt.to_vec();
    tokio::task::spawn_blocking(move || {
        let mut out = Zeroizing::new([0u8; 32]);
        Argon2::default()
            .hash_password_into(master.as_bytes(), &salt, out.as_mut())
            .map_err(internal)?;
        Ok(out)
    })
    .await
    .map_err(internal)?
}

fn encrypt(key: &Key, plain: &[u8]) -> Result<Vec<u8>> {
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(internal)?;
    let mut nonce = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce);
    let ct = cipher
        .encrypt(XNonce::from_slice(&nonce), plain)
        .map_err(internal)?;
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn decrypt(key: &Key, blob: &[u8]) -> Result<Vec<u8>> {
    if blob.len() <= NONCE_LEN {
        return Err(internal("blob cifrado truncado"));
    }
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_slice()).map_err(internal)?;
    let (nonce, ct) = blob.split_at(NONCE_LEN);
    cipher
        .decrypt(XNonce::from_slice(nonce), ct)
        .map_err(|_| internal("no se pudo descifrar (clave incorrecta o datos alterados)"))
}

fn validate_master(master: &str) -> Result<()> {
    let len = master.chars().count();
    if len < MIN_MASTER_LEN {
        return Err(NexusError::validation(format!(
            "la contraseña maestra debe tener al menos {MIN_MASTER_LEN} caracteres"
        )));
    }
    if len > MAX_MASTER_LEN {
        return Err(NexusError::validation(
            "la contraseña maestra es demasiado larga",
        ));
    }
    Ok(())
}

fn validate_entry(
    title: &str,
    username: &str,
    password: &str,
    url: &str,
    notes: &str,
    tags: &[String],
) -> Result<()> {
    validate::title(title, "el título")?;
    if username.chars().count() > 300 {
        return Err(NexusError::validation(
            "el usuario no puede superar 300 caracteres",
        ));
    }
    if password.chars().count() > 1_000 {
        return Err(NexusError::validation(
            "la contraseña no puede superar 1000 caracteres",
        ));
    }
    if !url.trim().is_empty() {
        validate::url(url.trim())?;
    }
    validate::long_text(notes, "las notas", 10_000)?;
    validate::tags(tags)?;
    Ok(())
}

fn to_view(e: &VaultEntry) -> VaultEntryView {
    VaultEntryView {
        id: e.id.clone(),
        title: e.title.clone(),
        username: e.username.clone(),
        url: e.url.clone(),
        tags: e.tags.clone(),
        favorite: e.favorite,
        updated_at: e.updated_at.clone(),
    }
}

impl VaultService {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            session: Arc::new(Mutex::new(None)),
        }
    }

    /// Clave de la sesión actual; renueva la inactividad y bloquea si ha expirado.
    fn key(&self) -> Result<Key> {
        let mut guard = self.session.lock().map_err(internal)?;
        match guard.as_mut() {
            Some(s) if s.last_used.elapsed() < IDLE_LOCK => {
                s.last_used = Instant::now();
                Ok(s.key.clone())
            }
            Some(_) => {
                *guard = None;
                Err(NexusError::VaultLocked(
                    "la bóveda se bloqueó por inactividad".into(),
                ))
            }
            None => Err(NexusError::VaultLocked(
                "desbloquea la bóveda para continuar".into(),
            )),
        }
    }

    fn set_session(&self, key: Key) -> Result<()> {
        let mut guard = self.session.lock().map_err(internal)?;
        *guard = Some(Session {
            key,
            last_used: Instant::now(),
        });
        Ok(())
    }

    pub fn lock(&self) -> Result<()> {
        let mut guard = self.session.lock().map_err(internal)?;
        *guard = None;
        Ok(())
    }

    pub async fn status(&self) -> Result<VaultStatus> {
        let initialized = repos::vault::get_meta(&self.db).await?.is_some();
        let unlocked = self.key().is_ok();
        Ok(VaultStatus {
            initialized,
            unlocked,
        })
    }

    /// Crea la bóveda con su contraseña maestra y la deja desbloqueada.
    pub async fn setup(&self, master: &str) -> Result<VaultStatus> {
        validate_master(master)?;
        if repos::vault::get_meta(&self.db).await?.is_some() {
            return Err(NexusError::Conflict("la bóveda ya está creada".into()));
        }
        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);
        let key = derive_key(master, &salt).await?;
        let verifier = encrypt(&key, VERIFIER_PLAIN)?;
        repos::vault::insert_meta(&self.db, &salt, &verifier, &now_str()).await?;
        self.set_session(key)?;
        Ok(VaultStatus {
            initialized: true,
            unlocked: true,
        })
    }

    pub async fn unlock(&self, master: &str) -> Result<VaultStatus> {
        let meta = repos::vault::get_meta(&self.db).await?.ok_or_else(|| {
            NexusError::validation("crea primero la bóveda con tu contraseña maestra")
        })?;
        let key = derive_key(master, &meta.salt).await?;
        let check = decrypt(&key, &meta.verifier)
            .map_err(|_| NexusError::validation("contraseña maestra incorrecta"))?;
        if check != VERIFIER_PLAIN {
            return Err(NexusError::validation("contraseña maestra incorrecta"));
        }
        self.set_session(key)?;
        Ok(VaultStatus {
            initialized: true,
            unlocked: true,
        })
    }

    fn open(&self, key: &Key, row: &repos::vault::VaultRow) -> Result<VaultEntry> {
        let plain = decrypt(key, &row.payload)?;
        let mut entry: VaultEntry = serde_json::from_slice(&plain).map_err(internal)?;
        entry.id = row.id.clone();
        entry.created_at = row.created_at.clone();
        entry.updated_at = row.updated_at.clone();
        Ok(entry)
    }

    pub async fn list(&self) -> Result<Vec<VaultEntryView>> {
        let key = self.key()?;
        let rows = repos::vault::list(&self.db).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(to_view(&self.open(&key, row)?));
        }
        Ok(out)
    }

    pub async fn get(&self, id: &str) -> Result<VaultEntry> {
        let key = self.key()?;
        let row = repos::vault::get(&self.db, id)
            .await?
            .ok_or_else(|| NexusError::not_found("entrada de bóveda", id))?;
        self.open(&key, &row)
    }

    pub async fn create(&self, data: CreateVaultEntry, actor: &str) -> Result<VaultEntryView> {
        let key = self.key()?;
        let title = data.title.trim().to_string();
        validate_entry(
            &title,
            &data.username,
            &data.password,
            &data.url,
            &data.notes,
            &data.tags,
        )?;
        let now = now_str();
        let id = new_id();
        let entry = VaultEntry {
            id: id.clone(),
            title,
            username: data.username,
            password: data.password,
            url: data.url.trim().to_string(),
            notes: data.notes,
            tags: data.tags,
            favorite: data.favorite,
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        let payload = encrypt(&key, &serde_json::to_vec(&entry).map_err(internal)?)?;
        repos::vault::insert(&self.db, &id, &payload, &now).await?;
        repos::activity::record(
            &self.db,
            "created",
            "vault",
            Some(&id),
            "Entrada de bóveda creada",
            actor,
            None,
        )
        .await?;
        Ok(to_view(&entry))
    }

    pub async fn update(
        &self,
        id: &str,
        patch: UpdateVaultEntry,
        actor: &str,
    ) -> Result<VaultEntryView> {
        let key = self.key()?;
        let row = repos::vault::get(&self.db, id)
            .await?
            .ok_or_else(|| NexusError::not_found("entrada de bóveda", id))?;
        let mut e = self.open(&key, &row)?;
        if let Some(v) = patch.title {
            e.title = v.trim().to_string();
        }
        if let Some(v) = patch.username {
            e.username = v;
        }
        if let Some(v) = patch.password {
            e.password = v;
        }
        if let Some(v) = patch.url {
            e.url = v.trim().to_string();
        }
        if let Some(v) = patch.notes {
            e.notes = v;
        }
        if let Some(v) = patch.tags {
            e.tags = v;
        }
        if let Some(v) = patch.favorite {
            e.favorite = v;
        }
        validate_entry(
            &e.title,
            &e.username,
            &e.password,
            &e.url,
            &e.notes,
            &e.tags,
        )?;
        let now = now_str();
        e.updated_at = now.clone();
        let payload = encrypt(&key, &serde_json::to_vec(&e).map_err(internal)?)?;
        repos::vault::update_payload(&self.db, id, &payload, &now).await?;
        repos::activity::record(
            &self.db,
            "updated",
            "vault",
            Some(id),
            "Entrada de bóveda actualizada",
            actor,
            None,
        )
        .await?;
        Ok(to_view(&e))
    }

    pub async fn delete(&self, id: &str, actor: &str) -> Result<()> {
        self.key()?;
        repos::vault::soft_delete(&self.db, id, &now_str()).await?;
        repos::activity::record(
            &self.db,
            "deleted",
            "vault",
            Some(id),
            "Entrada de bóveda eliminada",
            actor,
            None,
        )
        .await?;
        Ok(())
    }

    /// Genera una contraseña aleatoria con al menos un carácter de cada clase activa.
    pub fn generate(options: &PasswordOptions) -> Result<String> {
        if !(MIN_GEN_LEN..=MAX_GEN_LEN).contains(&options.length) {
            return Err(NexusError::validation(format!(
                "la longitud debe estar entre {MIN_GEN_LEN} y {MAX_GEN_LEN}"
            )));
        }
        let mut classes: Vec<Vec<char>> = Vec::new();
        if options.lower {
            classes.push("abcdefghijkmnopqrstuvwxyz".chars().collect());
        }
        if options.upper {
            classes.push("ABCDEFGHJKLMNPQRSTUVWXYZ".chars().collect());
        }
        if options.digits {
            classes.push("23456789".chars().collect());
        }
        if options.symbols {
            classes.push(SYMBOLS.chars().collect());
        }
        if classes.is_empty() {
            return Err(NexusError::validation("elige al menos un tipo de carácter"));
        }
        let all: Vec<char> = classes.iter().flatten().copied().collect();
        let mut out: Vec<char> = Vec::with_capacity(options.length);
        for class in &classes {
            out.push(*class.choose(&mut OsRng).expect("clase no vacía"));
        }
        while out.len() < options.length {
            out.push(*all.choose(&mut OsRng).expect("alfabeto no vacío"));
        }
        out.shuffle(&mut OsRng);
        Ok(out.into_iter().collect())
    }

    /// Estimación heurística (longitud, variedad de clases, repeticiones). No es zxcvbn.
    pub fn strength(password: &str) -> PasswordStrength {
        const LABELS: [&str; 5] = ["Muy débil", "Débil", "Aceptable", "Fuerte", "Muy fuerte"];
        let len = password.chars().count();
        let classes = [
            password.chars().any(|c| c.is_ascii_lowercase()),
            password.chars().any(|c| c.is_ascii_uppercase()),
            password.chars().any(|c| c.is_ascii_digit()),
            password.chars().any(|c| !c.is_ascii_alphanumeric()),
        ]
        .iter()
        .filter(|b| **b)
        .count();
        let mut score: u8 = match len {
            0..=7 => 0,
            8..=11 => 1,
            12..=15 => 2,
            _ => 3,
        };
        if classes >= 3 {
            score += 1;
        }
        let uniform = len > 0
            && password
                .chars()
                .all(|c| c == password.chars().next().unwrap());
        if uniform || len < 6 {
            score = 0;
        }
        let score = score.min(4);
        PasswordStrength {
            score,
            label: LABELS[score as usize].to_string(),
        }
    }
}
