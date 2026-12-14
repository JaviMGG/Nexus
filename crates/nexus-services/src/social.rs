//! Módulo Social: mensajería cifrada de extremo a extremo entre NEXUS, sin servidor.
//!
//! - Identidad: clave de transporte (iroh) y cuenta Olm, guardadas cifradas con la contraseña propia
//!   de Social (Argon2id + XChaCha20). Es independiente de la bóveda de contraseñas.
//! - 1:1: invitación de un solo uso (clave Olm de un solo uso) y sesión Olm (X3DH + Double Ratchet).
//! - Grupos: cada miembro tiene su sender key (Megolm). El creador reenvía las claves entre
//!   miembros; los mensajes de grupo viajan directos a cada miembro.
//! - Entrega: cola de salida persistente con reintentos y acuse de recibo. Lo recibido se
//!   deduplica por id de mensaje.

use std::sync::{Arc, RwLock};
use std::time::Instant;

use argon2::Argon2;
use zeroize::Zeroizing;

use base64::Engine;
use chrono::{Duration, Utc};
use nexus_core::{
    new_id, CreateNote, InviteCard, MemberCard, NexusError, Result, SocialContact,
    SocialConversation, SocialMessage, SocialPayload, SocialStatus,
};
use nexus_db::{repos, Db};
use nexus_e2ee::{
    open, seal, GroupReceiver, GroupSender, Identity, PairSession, PickleKey, PublicIdentity,
};
use nexus_transport::{node_id_from_secret, Transport};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::canvas::CanvasService;
use crate::files::FileService;
use crate::notes::NoteService;

const INVITE_PREFIX: &str = "NEXUS-SOCIAL:";
const IDLE_LOCK: std::time::Duration = std::time::Duration::from_secs(15 * 60);
const MIN_PASSPHRASE_LEN: usize = 8;
const MAX_PASSPHRASE_LEN: usize = 256;
const SALT_LEN: usize = 16;
const VERIFIER_PLAIN: &[u8] = b"nexus-social-v1";
const MAX_NAME_CHARS: usize = 60;
const MAX_TEXT_CHARS: usize = 10_000;
const OUTBOX_TTL_DAYS: i64 = 30;

#[derive(Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum WireFrame {
    Direct {
        msg_id: String,
        name: String,
        identity: PublicIdentity,
        #[serde(with = "b64")]
        bytes: Vec<u8>,
    },
    Group {
        msg_id: String,
        conversation_id: String,
        #[serde(with = "b64")]
        bytes: Vec<u8>,
    },
    Ack {
        msg_id: String,
    },
}

mod b64 {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &Vec<u8>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD
            .decode(s)
            .map_err(serde::de::Error::custom)
    }
}

struct Session {
    key: Zeroizing<[u8; 32]>,
    last_used: Instant,
}

#[derive(Clone)]
pub struct SocialService {
    db: Db,
    session: Arc<std::sync::Mutex<Option<Session>>>,
    files: FileService,
    notes: NoteService,
    canvas: CanvasService,
    transport: Arc<RwLock<Option<Arc<dyn Transport>>>>,
    /// Serializa todas las operaciones que avanzan sesiones o identidad cifradas.
    ratchet: Arc<Mutex<()>>,
}

fn internal<E: std::fmt::Display>(e: E) -> NexusError {
    NexusError::Internal(format!("social: {e}"))
}

fn locked(detail: &str) -> NexusError {
    NexusError::PermissionDenied(format!("Social está bloqueado: {detail}"))
}

fn validate_passphrase(passphrase: &str) -> Result<()> {
    let len = passphrase.chars().count();
    if len < MIN_PASSPHRASE_LEN {
        return Err(NexusError::validation(format!(
            "la contraseña de Social debe tener al menos {MIN_PASSPHRASE_LEN} caracteres"
        )));
    }
    if len > MAX_PASSPHRASE_LEN {
        return Err(NexusError::validation(
            "la contraseña de Social es demasiado larga",
        ));
    }
    Ok(())
}

async fn derive_key(passphrase: &str, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
    let passphrase = passphrase.to_string();
    let salt = salt.to_vec();
    tokio::task::spawn_blocking(move || {
        let mut out = Zeroizing::new([0u8; 32]);
        Argon2::default()
            .hash_password_into(passphrase.as_bytes(), &salt, out.as_mut())
            .map_err(internal)?;
        Ok(out)
    })
    .await
    .map_err(internal)?
}

fn ts() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%S%.6fZ").to_string()
}

fn dm_id(peer: &str) -> String {
    format!("dm:{peer}")
}

fn dm_peer(conversation_id: &str) -> Option<&str> {
    conversation_id.strip_prefix("dm:")
}

fn backoff(attempts: i64) -> Duration {
    let secs = (10i64 << attempts.clamp(0, 10)).min(60);
    Duration::seconds(secs)
}

fn validate_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(NexusError::validation("el nombre no puede estar vacío"));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(NexusError::validation(format!(
            "el nombre no puede superar {MAX_NAME_CHARS} caracteres"
        )));
    }
    Ok(name.to_string())
}

/// Nombre que llega de un par: nunca falla, pero sí se acota.
fn sanitize_name(name: &str) -> String {
    let trimmed: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
    if trimmed.is_empty() {
        "Contacto".to_string()
    } else {
        trimmed
    }
}

fn encode_invite(card: &InviteCard) -> Result<String> {
    let json = serde_json::to_vec(card).map_err(internal)?;
    Ok(format!(
        "{INVITE_PREFIX}{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json)
    ))
}

fn decode_invite(code: &str) -> Result<InviteCard> {
    let body = code
        .trim()
        .strip_prefix(INVITE_PREFIX)
        .ok_or_else(|| NexusError::validation("el código de invitación no es válido"))?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|_| NexusError::validation("el código de invitación no es válido"))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| NexusError::validation("el código de invitación no es válido"))
}

fn payload_kind(payload: &SocialPayload) -> &'static str {
    match payload {
        SocialPayload::Text { .. } => "text",
        SocialPayload::Item { .. } => "item",
        SocialPayload::File { .. } => "file",
        _ => "control",
    }
}

impl SocialService {
    pub fn new(db: Db, files: FileService) -> Self {
        Self {
            notes: NoteService { db: db.clone() },
            canvas: CanvasService { db: db.clone() },
            db,
            session: Arc::new(std::sync::Mutex::new(None)),
            files,
            transport: Arc::new(RwLock::new(None)),
            ratchet: Arc::new(Mutex::new(())),
        }
    }

    pub fn attach_transport(&self, transport: Arc<dyn Transport>) {
        *self.transport.write().unwrap() = Some(transport);
    }

    fn transport(&self) -> Option<Arc<dyn Transport>> {
        self.transport.read().unwrap().clone()
    }

    fn key(&self) -> Result<PickleKey> {
        let mut guard = self.session.lock().map_err(internal)?;
        match guard.as_mut() {
            Some(s) if s.last_used.elapsed() < IDLE_LOCK => {
                s.last_used = Instant::now();
                Ok(*s.key)
            }
            Some(_) => {
                *guard = None;
                Err(locked("se bloqueó por inactividad"))
            }
            None => Err(locked("introduce tu contraseña para continuar")),
        }
    }

    /// Estado de desbloqueo sin renovar la inactividad (para sondeos de fondo).
    pub fn is_unlocked(&self) -> bool {
        match self.session.lock() {
            Ok(guard) => guard
                .as_ref()
                .is_some_and(|s| s.last_used.elapsed() < IDLE_LOCK),
            Err(_) => false,
        }
    }

    pub fn lock(&self) -> Result<()> {
        *self.session.lock().map_err(internal)? = None;
        Ok(())
    }

    fn set_session(&self, key: Zeroizing<[u8; 32]>) -> Result<()> {
        *self.session.lock().map_err(internal)? = Some(Session {
            key,
            last_used: Instant::now(),
        });
        Ok(())
    }

    pub async fn unlock(&self, passphrase: &str) -> Result<SocialStatus> {
        let meta = repos::social::get_meta(&self.db)
            .await?
            .ok_or_else(|| NexusError::validation("crea primero tu identidad social"))?;
        let kek = derive_key(passphrase, &meta.salt).await?;
        let wrong = || NexusError::validation("contraseña de Social incorrecta");
        let plain = open(&kek, &meta.verifier).map_err(|_| wrong())?;
        let key = if plain == VERIFIER_PLAIN {
            kek
        } else {
            let dek: [u8; 32] = plain.try_into().map_err(|_| wrong())?;
            Zeroizing::new(dek)
        };
        self.set_session(key)?;
        self.status().await
    }

    pub async fn change_passphrase(&self, passphrase: &str) -> Result<()> {
        let key = self.key()?;
        validate_passphrase(passphrase)?;
        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);
        let kek = derive_key(passphrase, &salt).await?;
        let wrapped = seal(&kek, key.as_slice()).map_err(internal)?;
        repos::social::update_meta(&self.db, &salt, &wrapped).await
    }

    async fn identity_row(&self) -> Result<repos::social::IdentityRow> {
        repos::social::get_identity(&self.db)
            .await?
            .ok_or_else(|| NexusError::validation("crea primero tu identidad social"))
    }

    async fn load_identity(&self) -> Result<(Identity, PickleKey, String)> {
        let key = self.key()?;
        let row = self.identity_row().await?;
        let identity = Identity::unpickle(&row.olm_pickle, &key).map_err(internal)?;
        Ok((identity, key, row.name))
    }

    async fn save_identity(&self, identity: &Identity, key: &PickleKey) -> Result<()> {
        repos::social::update_olm_pickle(&self.db, &identity.pickle(key)).await
    }

    pub async fn node_secret(&self) -> Result<[u8; 32]> {
        let key = self.key()?;
        let row = self.identity_row().await?;
        let bytes = open(&key, &row.node_secret).map_err(internal)?;
        bytes
            .try_into()
            .map_err(|_| internal("clave de nodo corrupta"))
    }

    async fn my_id(&self) -> Result<String> {
        Ok(self.identity_row().await?.node_id)
    }

    pub async fn status(&self) -> Result<SocialStatus> {
        let row = repos::social::get_identity(&self.db).await?;
        Ok(SocialStatus {
            initialized: row.is_some(),
            unlocked: self.is_unlocked(),
            node_id: row.as_ref().map(|r| r.node_id.clone()),
            name: row.map(|r| r.name),
            online: self.transport().is_some(),
        })
    }

    pub async fn setup(&self, name: &str, passphrase: &str) -> Result<SocialStatus> {
        let name = validate_name(name)?;
        validate_passphrase(passphrase)?;
        if repos::social::get_identity(&self.db).await?.is_some() {
            return Err(NexusError::Conflict(
                "ya tienes una identidad social".into(),
            ));
        }
        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);
        let kek = derive_key(passphrase, &salt).await?;
        let mut dek = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(dek.as_mut());
        let wrapped = seal(&kek, dek.as_slice()).map_err(internal)?;
        let now = ts();
        repos::social::insert_meta(&self.db, &salt, &wrapped, &now).await?;
        let key = dek;
        let _guard = self.ratchet.lock().await;
        let mut secret = [0u8; 32];
        OsRng.fill_bytes(&mut secret);
        let identity = Identity::new();
        let sealed = seal(&key, &secret).map_err(internal)?;
        let node_id = node_id_from_secret(&secret);
        repos::social::insert_identity(
            &self.db,
            &node_id,
            &sealed,
            &identity.pickle(&key),
            &name,
            &now,
        )
        .await?;
        drop(_guard);
        self.set_session(key)?;
        self.status().await
    }

    pub async fn create_invite(&self) -> Result<String> {
        let _guard = self.ratchet.lock().await;
        let (mut identity, key, name) = self.load_identity().await?;
        let one_time_key = identity
            .generate_one_time_keys(1)
            .into_iter()
            .next()
            .ok_or_else(|| internal("no se pudo generar la clave de invitación"))?;
        self.save_identity(&identity, &key).await?;
        let public = identity.public_identity();
        let card = InviteCard {
            node_id: self.my_id().await?,
            name,
            curve25519: public.curve25519,
            ed25519: public.ed25519,
            one_time_key,
        };
        encode_invite(&card)
    }

    pub async fn list_contacts(&self) -> Result<Vec<SocialContact>> {
        let rows = repos::social::list_contacts(&self.db).await?;
        Ok(rows
            .into_iter()
            .map(|r| SocialContact {
                id: r.id,
                name: r.name,
                created_at: r.created_at,
            })
            .collect())
    }

    pub async fn accept_invite(&self, code: &str) -> Result<SocialContact> {
        let card = decode_invite(code)?;
        let me = self.my_id().await?;
        if card.node_id == me {
            return Err(NexusError::validation("no puedes añadirte a ti mismo"));
        }
        if repos::social::get_contact(&self.db, &card.node_id)
            .await?
            .is_some()
        {
            return Err(NexusError::Conflict("ya tienes a este contacto".into()));
        }
        let name = sanitize_name(&card.name);
        let now = ts();
        {
            let _guard = self.ratchet.lock().await;
            let (identity, key, _) = self.load_identity().await?;
            let peer = PublicIdentity {
                curve25519: card.curve25519.clone(),
                ed25519: card.ed25519.clone(),
            };
            let session = PairSession::outbound(&identity, &peer, &card.one_time_key)
                .map_err(|_| NexusError::validation("el código de invitación no es válido"))?;
            repos::social::upsert_contact(
                &self.db,
                &repos::social::ContactRow {
                    id: card.node_id.clone(),
                    name: name.clone(),
                    curve25519: card.curve25519.clone(),
                    ed25519: card.ed25519.clone(),
                    created_at: now.clone(),
                },
            )
            .await?;
            self.ensure_direct(&card.node_id, &name, &now).await?;
            repos::social::upsert_session(&self.db, &card.node_id, &session.pickle(&key), &now)
                .await?;
        }
        self.send_direct(&card.node_id, &new_id(), &SocialPayload::Hello)
            .await?;
        Ok(SocialContact {
            id: card.node_id,
            name,
            created_at: now,
        })
    }

    async fn ensure_direct(&self, peer: &str, name: &str, now: &str) -> Result<()> {
        let id = dm_id(peer);
        repos::social::insert_conversation(
            &self.db,
            &repos::social::ConversationRow {
                id: id.clone(),
                kind: "direct".into(),
                name: name.to_string(),
                creator_id: peer.to_string(),
                last_message_at: None,
            },
            now,
        )
        .await?;
        repos::social::upsert_member(&self.db, &id, peer, name).await
    }

    /// Cifra con la sesión Olm del contacto y encola el frame. Devuelve tras intentar el envío.
    async fn send_direct(&self, peer: &str, msg_id: &str, payload: &SocialPayload) -> Result<()> {
        let frame = {
            let _guard = self.ratchet.lock().await;
            let (identity, key, name) = self.load_identity().await?;
            let pickle = repos::social::get_session(&self.db, peer)
                .await?
                .ok_or_else(|| NexusError::validation("no hay sesión con este contacto"))?;
            let mut session = PairSession::unpickle(&pickle, &key).map_err(internal)?;
            let plain = serde_json::to_vec(payload).map_err(internal)?;
            let wire = session.encrypt(&plain).map_err(internal)?;
            repos::social::upsert_session(&self.db, peer, &session.pickle(&key), &ts()).await?;
            serde_json::to_vec(&WireFrame::Direct {
                msg_id: msg_id.to_string(),
                name,
                identity: identity.public_identity(),
                bytes: wire,
            })
            .map_err(internal)?
        };
        repos::social::enqueue(&self.db, msg_id, peer, &frame, &ts()).await?;
        self.flush(Some(peer)).await
    }

    async fn send_group(
        &self,
        conversation_id: &str,
        msg_id: &str,
        payload: &SocialPayload,
        recipients: &[String],
    ) -> Result<()> {
        if recipients.is_empty() {
            return Ok(());
        }
        let frame = {
            let _guard = self.ratchet.lock().await;
            let key = self.key()?;
            let me = self.my_id().await?;
            let row = repos::social::get_group_session(&self.db, conversation_id, &me)
                .await?
                .ok_or_else(|| internal("falta tu clave de envío del grupo"))?;
            let mut sender = GroupSender::unpickle(&row.pickle, &key).map_err(internal)?;
            let plain = serde_json::to_vec(payload).map_err(internal)?;
            let wire = sender.encrypt(&plain);
            repos::social::update_group_pickle(
                &self.db,
                conversation_id,
                &me,
                &sender.pickle(&key),
            )
            .await?;
            serde_json::to_vec(&WireFrame::Group {
                msg_id: msg_id.to_string(),
                conversation_id: conversation_id.to_string(),
                bytes: wire,
            })
            .map_err(internal)?
        };
        for peer in recipients {
            repos::social::enqueue(&self.db, msg_id, peer, &frame, &ts()).await?;
        }
        for peer in recipients {
            self.flush(Some(peer)).await?;
        }
        Ok(())
    }

    async fn store_message(
        &self,
        conversation_id: &str,
        id: &str,
        sender_id: &str,
        mine: bool,
        payload: &SocialPayload,
        status: &str,
    ) -> Result<SocialMessage> {
        let key = self.key()?;
        let created_at = ts();
        let body = seal(&key, &serde_json::to_vec(payload).map_err(internal)?).map_err(internal)?;
        repos::social::insert_message(
            &self.db,
            &repos::social::MessageRow {
                id: id.to_string(),
                conversation_id: conversation_id.to_string(),
                sender_id: sender_id.to_string(),
                mine,
                kind: payload_kind(payload).to_string(),
                body,
                status: status.to_string(),
                created_at: created_at.clone(),
            },
        )
        .await?;
        repos::social::touch_conversation(&self.db, conversation_id, &created_at).await?;
        Ok(SocialMessage {
            id: id.to_string(),
            conversation_id: conversation_id.to_string(),
            sender_id: sender_id.to_string(),
            mine,
            kind: payload_kind(payload).to_string(),
            payload: payload.clone(),
            status: status.to_string(),
            created_at,
        })
    }

    /// Guarda el mensaje propio y lo entrega. `wire` puede diferir de `stored` (archivos: el
    /// contenido base64 solo viaja por la red).
    async fn dispatch_content(
        &self,
        conversation_id: &str,
        stored: SocialPayload,
        wire: SocialPayload,
    ) -> Result<SocialMessage> {
        let conv = self.conversation_row(conversation_id).await?;
        let me = self.my_id().await?;
        let msg_id = new_id();
        let recipients: Vec<String> = if conv.kind == "direct" {
            dm_peer(&conv.id)
                .map(|p| vec![p.to_string()])
                .unwrap_or_default()
        } else {
            repos::social::list_members(&self.db, &conv.id)
                .await?
                .into_iter()
                .map(|m| m.peer_id)
                .filter(|p| *p != me)
                .collect()
        };
        let status = if recipients.is_empty() {
            "delivered"
        } else {
            "pending"
        };
        let message = self
            .store_message(conversation_id, &msg_id, &me, true, &stored, status)
            .await?;
        if conv.kind == "direct" {
            if let Some(peer) = recipients.first() {
                self.send_direct(peer, &msg_id, &wire).await?;
            }
        } else {
            self.send_group(conversation_id, &msg_id, &wire, &recipients)
                .await?;
        }
        Ok(message)
    }

    async fn conversation_row(&self, id: &str) -> Result<repos::social::ConversationRow> {
        repos::social::get_conversation(&self.db, id)
            .await?
            .ok_or_else(|| NexusError::NotFound(format!("conversación {id}")))
    }

    async fn conversation_view(
        &self,
        row: repos::social::ConversationRow,
    ) -> Result<SocialConversation> {
        let members = repos::social::list_members(&self.db, &row.id)
            .await?
            .into_iter()
            .map(|m| MemberCard {
                id: m.peer_id,
                name: m.name,
            })
            .collect();
        Ok(SocialConversation {
            id: row.id,
            kind: row.kind,
            name: row.name,
            creator_id: row.creator_id,
            members,
            last_message_at: row.last_message_at,
        })
    }

    pub async fn list_conversations(&self) -> Result<Vec<SocialConversation>> {
        let rows = repos::social::list_conversations(&self.db).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(self.conversation_view(row).await?);
        }
        Ok(out)
    }

    pub async fn get_conversation(&self, id: &str) -> Result<SocialConversation> {
        let row = self.conversation_row(id).await?;
        self.conversation_view(row).await
    }

    pub async fn list_messages(
        &self,
        conversation_id: &str,
        limit: i64,
    ) -> Result<Vec<SocialMessage>> {
        self.conversation_row(conversation_id).await?;
        let key = self.key()?;
        let rows =
            repos::social::list_messages(&self.db, conversation_id, limit.clamp(1, 500)).await?;
        rows.into_iter().map(|r| message_view(r, &key)).collect()
    }

    pub async fn send_text(&self, conversation_id: &str, text: &str) -> Result<SocialMessage> {
        let text = text.trim();
        if text.is_empty() {
            return Err(NexusError::validation("el mensaje está vacío"));
        }
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err(NexusError::validation(format!(
                "el mensaje no puede superar {MAX_TEXT_CHARS} caracteres"
            )));
        }
        let payload = SocialPayload::Text {
            text: text.to_string(),
        };
        self.dispatch_content(conversation_id, payload.clone(), payload)
            .await
    }

    pub async fn send_file(&self, conversation_id: &str, file_id: &str) -> Result<SocialMessage> {
        let (meta, bytes) = self.files.read(file_id).await?;
        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let wire = SocialPayload::File {
            name: meta.name.clone(),
            mime: meta.mime.clone(),
            data,
            file_id: String::new(),
        };
        let stored = SocialPayload::File {
            name: meta.name,
            mime: meta.mime,
            data: String::new(),
            file_id: file_id.to_string(),
        };
        self.dispatch_content(conversation_id, stored, wire).await
    }

    /// Comparte una nota o un canvas de NEXUS. El receptor lo importa explícitamente.
    pub async fn send_item(
        &self,
        conversation_id: &str,
        item_kind: &str,
        ref_id: &str,
    ) -> Result<SocialMessage> {
        let (title, data) = match item_kind {
            "note" => {
                let note = self.notes.get(ref_id).await?;
                (
                    note.title.clone(),
                    json!({ "content": note.content, "url": note.url, "tags": note.tags }),
                )
            }
            "canvas" => {
                let canvas = self.canvas.get(ref_id).await?;
                (canvas.name.clone(), self.canvas.export_json(ref_id).await?)
            }
            _ => return Err(NexusError::validation("tipo de elemento no compartible")),
        };
        let payload = SocialPayload::Item {
            item_kind: item_kind.to_string(),
            title,
            data,
        };
        self.dispatch_content(conversation_id, payload.clone(), payload)
            .await
    }

    /// Importa un elemento recibido como nota o canvas propios.
    pub async fn import_item(&self, message_id: &str) -> Result<Value> {
        let key = self.key()?;
        let row = repos::social::get_message(&self.db, message_id)
            .await?
            .ok_or_else(|| NexusError::NotFound(format!("mensaje {message_id}")))?;
        let payload: SocialPayload =
            serde_json::from_slice(&open(&key, &row.body).map_err(internal)?).map_err(internal)?;
        let SocialPayload::Item {
            item_kind,
            title,
            data,
        } = payload
        else {
            return Err(NexusError::validation("este mensaje no es un elemento"));
        };
        match item_kind.as_str() {
            "note" => {
                let content = data
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let url = data.get("url").and_then(Value::as_str).map(str::to_string);
                let tags: Vec<String> = data
                    .get("tags")
                    .and_then(|t| serde_json::from_value(t.clone()).ok())
                    .unwrap_or_default();
                let note = self
                    .notes
                    .create(
                        CreateNote {
                            title,
                            content,
                            kind: None,
                            url,
                            project_id: None,
                            tags,
                            pinned: None,
                        },
                        "user",
                    )
                    .await?;
                Ok(json!({ "kind": "note", "id": note.id }))
            }
            "canvas" => {
                let canvas = self.canvas.import_json(data, Some(title), "user").await?;
                Ok(json!({ "kind": "canvas", "id": canvas.id }))
            }
            _ => Err(NexusError::validation("tipo de elemento no reconocido")),
        }
    }

    pub async fn create_group(
        &self,
        name: &str,
        member_ids: &[String],
    ) -> Result<SocialConversation> {
        let name = validate_name(name)?;
        let mut members: Vec<String> = member_ids.to_vec();
        members.sort();
        members.dedup();
        if members.is_empty() {
            return Err(NexusError::validation("elige al menos un contacto"));
        }
        let me = self.my_id().await?;
        let mut contacts = Vec::with_capacity(members.len());
        for id in &members {
            if *id == me {
                continue;
            }
            let contact = repos::social::get_contact(&self.db, id)
                .await?
                .ok_or_else(|| NexusError::validation("solo puedes añadir contactos"))?;
            contacts.push(contact);
        }
        if contacts.is_empty() {
            return Err(NexusError::validation("elige al menos un contacto"));
        }
        let my_name = self.identity_row().await?.name;
        let conversation_id = new_id();
        let now = ts();
        let session_key = {
            let _guard = self.ratchet.lock().await;
            let key = self.key()?;
            repos::social::insert_conversation(
                &self.db,
                &repos::social::ConversationRow {
                    id: conversation_id.clone(),
                    kind: "group".into(),
                    name: name.clone(),
                    creator_id: me.clone(),
                    last_message_at: None,
                },
                &now,
            )
            .await?;
            repos::social::upsert_member(&self.db, &conversation_id, &me, &my_name).await?;
            for c in &contacts {
                repos::social::upsert_member(&self.db, &conversation_id, &c.id, &c.name).await?;
            }
            let sender = GroupSender::new();
            let session_key = sender.session_key();
            repos::social::upsert_group_session(
                &self.db,
                &conversation_id,
                &me,
                &sender.pickle(&key),
                &seal(&key, session_key.as_bytes()).map_err(internal)?,
                true,
                0,
            )
            .await?;
            session_key
        };
        let roster = self.roster(&conversation_id).await?;
        for c in &contacts {
            self.send_direct(
                &c.id,
                &new_id(),
                &SocialPayload::GroupInvite {
                    conversation_id: conversation_id.clone(),
                    name: name.clone(),
                    members: roster.clone(),
                },
            )
            .await?;
            self.send_direct(
                &c.id,
                &new_id(),
                &SocialPayload::GroupKey {
                    conversation_id: conversation_id.clone(),
                    sender_id: me.clone(),
                    session_key: session_key.clone(),
                    version: 0,
                },
            )
            .await?;
        }
        repos::activity::record(
            &self.db,
            "social.group_created",
            "social",
            Some(&conversation_id),
            &format!("Grupo creado: {name}"),
            "user",
            None,
        )
        .await?;
        self.get_conversation(&conversation_id).await
    }

    async fn roster(&self, conversation_id: &str) -> Result<Vec<MemberCard>> {
        Ok(repos::social::list_members(&self.db, conversation_id)
            .await?
            .into_iter()
            .map(|m| MemberCard {
                id: m.peer_id,
                name: m.name,
            })
            .collect())
    }

    pub async fn add_member(
        &self,
        conversation_id: &str,
        peer_id: &str,
    ) -> Result<SocialConversation> {
        let conv = self.conversation_row(conversation_id).await?;
        let me = self.my_id().await?;
        if conv.kind != "group" {
            return Err(NexusError::validation(
                "solo se puede añadir gente a un grupo",
            ));
        }
        if conv.creator_id != me {
            return Err(NexusError::PermissionDenied(
                "solo el creador del grupo puede añadir miembros".into(),
            ));
        }
        let contact = repos::social::get_contact(&self.db, peer_id)
            .await?
            .ok_or_else(|| NexusError::validation("solo puedes añadir contactos"))?;
        let members = repos::social::list_members(&self.db, conversation_id).await?;
        if members.iter().any(|m| m.peer_id == peer_id) {
            return Err(NexusError::Conflict("ya es miembro del grupo".into()));
        }
        repos::social::upsert_member(&self.db, conversation_id, peer_id, &contact.name).await?;
        let roster = self.roster(conversation_id).await?;
        let keys = self.group_keys(conversation_id).await?;
        self.send_direct(
            peer_id,
            &new_id(),
            &SocialPayload::GroupInvite {
                conversation_id: conversation_id.to_string(),
                name: conv.name.clone(),
                members: roster.clone(),
            },
        )
        .await?;
        for (sender_id, session_key, version) in keys {
            self.send_direct(
                peer_id,
                &new_id(),
                &SocialPayload::GroupKey {
                    conversation_id: conversation_id.to_string(),
                    sender_id,
                    session_key,
                    version,
                },
            )
            .await?;
        }
        for m in members.iter().filter(|m| m.peer_id != me) {
            self.send_direct(
                &m.peer_id,
                &new_id(),
                &SocialPayload::GroupInvite {
                    conversation_id: conversation_id.to_string(),
                    name: conv.name.clone(),
                    members: roster.clone(),
                },
            )
            .await?;
        }
        self.get_conversation(conversation_id).await
    }

    async fn group_keys(&self, conversation_id: &str) -> Result<Vec<(String, String, i64)>> {
        let key = self.key()?;
        let rows = repos::social::list_group_sessions(&self.db, conversation_id).await?;
        rows.into_iter()
            .map(|r| {
                let bytes = open(&key, &r.session_key).map_err(internal)?;
                let session_key = String::from_utf8(bytes).map_err(internal)?;
                Ok((r.sender_id, session_key, r.version))
            })
            .collect()
    }

    /// Punto de entrada de todo lo recibido. Un error significa "no procesado": el emisor reintentará.
    pub async fn handle_inbound(&self, from: &str, bytes: &[u8]) -> Result<()> {
        let frame: WireFrame = match serde_json::from_slice(bytes) {
            Ok(frame) => frame,
            Err(e) => {
                tracing::warn!("frame social no válido de {from}: {e}");
                return Ok(());
            }
        };
        match frame {
            WireFrame::Ack { msg_id } => self.on_ack(from, &msg_id).await,
            WireFrame::Direct {
                msg_id,
                name,
                identity,
                bytes,
            } => {
                self.on_direct(from, &msg_id, &name, &identity, &bytes)
                    .await?;
                self.flush(Some(from)).await
            }
            WireFrame::Group {
                msg_id,
                conversation_id,
                bytes,
            } => {
                self.on_group(from, &msg_id, &conversation_id, &bytes)
                    .await?;
                self.flush(Some(from)).await
            }
        }
    }

    async fn on_ack(&self, from: &str, msg_id: &str) -> Result<()> {
        let remaining = repos::social::ack(&self.db, msg_id, from).await?;
        if remaining == 0 {
            repos::social::set_message_status(&self.db, msg_id, "delivered").await?;
        }
        Ok(())
    }

    async fn send_ack(&self, to: &str, msg_id: &str) {
        if let Some(transport) = self.transport() {
            let frame = serde_json::to_vec(&WireFrame::Ack {
                msg_id: msg_id.to_string(),
            });
            if let Ok(frame) = frame {
                let _ = transport.send(to, frame).await;
            }
        }
    }

    async fn on_direct(
        &self,
        from: &str,
        msg_id: &str,
        name: &str,
        identity: &PublicIdentity,
        wire: &[u8],
    ) -> Result<()> {
        if !repos::social::mark_seen(&self.db, msg_id, &ts()).await? {
            self.send_ack(from, msg_id).await;
            return Ok(());
        }
        let outcome = async {
            let payload = self.decrypt_direct(from, name, identity, wire).await?;
            self.apply_direct(from, msg_id, payload).await
        }
        .await;
        match outcome {
            Ok(()) => {
                self.send_ack(from, msg_id).await;
                Ok(())
            }
            Err(e) => {
                repos::social::unmark_seen(&self.db, msg_id).await?;
                Err(e)
            }
        }
    }

    async fn decrypt_direct(
        &self,
        from: &str,
        name: &str,
        identity: &PublicIdentity,
        wire: &[u8],
    ) -> Result<SocialPayload> {
        let _guard = self.ratchet.lock().await;
        let (mut account, key, _) = self.load_identity().await?;
        let contact = repos::social::get_contact(&self.db, from).await?;
        if let Some(c) = &contact {
            if c.curve25519 != identity.curve25519 {
                return Err(NexusError::PermissionDenied(
                    "la identidad de este contacto ha cambiado".into(),
                ));
            }
        }
        let mut plain = None;
        if let Some(pickle) = repos::social::get_session(&self.db, from).await? {
            let mut session = PairSession::unpickle(&pickle, &key).map_err(internal)?;
            if let Ok(bytes) = session.decrypt(wire) {
                repos::social::upsert_session(&self.db, from, &session.pickle(&key), &ts()).await?;
                plain = Some(bytes);
            }
        }
        if plain.is_none() {
            if !nexus_e2ee::is_prekey(wire) {
                return Err(internal("no se pudo descifrar el mensaje"));
            }
            let (session, bytes) =
                PairSession::inbound(&mut account, identity, wire).map_err(|_| {
                    internal("no se pudo abrir la sesión (invitación inválida o usada)")
                })?;
            let now = ts();
            let name = sanitize_name(name);
            if contact.is_none() {
                repos::social::upsert_contact(
                    &self.db,
                    &repos::social::ContactRow {
                        id: from.to_string(),
                        name: name.clone(),
                        curve25519: identity.curve25519.clone(),
                        ed25519: identity.ed25519.clone(),
                        created_at: now.clone(),
                    },
                )
                .await?;
            }
            self.ensure_direct(from, &name, &now).await?;
            repos::social::upsert_session(&self.db, from, &session.pickle(&key), &now).await?;
            self.save_identity(&account, &key).await?;
            plain = Some(bytes);
        }
        serde_json::from_slice(&plain.unwrap_or_default()).map_err(internal)
    }

    async fn apply_direct(&self, from: &str, msg_id: &str, payload: SocialPayload) -> Result<()> {
        match payload {
            SocialPayload::Hello => {
                let contact = repos::social::get_contact(&self.db, from).await?;
                let name = contact.map(|c| c.name).unwrap_or_else(|| "Contacto".into());
                self.ensure_direct(from, &name, &ts()).await
            }
            SocialPayload::GroupInvite { .. }
            | SocialPayload::GroupKey { .. }
            | SocialPayload::GroupLeft { .. }
            | SocialPayload::GroupRotate { .. } => self.apply_group_control(from, payload).await,
            SocialPayload::File {
                name, mime, data, ..
            } => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .map_err(|_| internal("archivo recibido no válido"))?;
                let meta = self.files.save(&name, &mime, &bytes).await?;
                let stored = SocialPayload::File {
                    name,
                    mime,
                    data: String::new(),
                    file_id: meta.id,
                };
                self.receive_content(from, msg_id, stored).await
            }
            other => self.receive_content(from, msg_id, other).await,
        }
    }

    async fn receive_content(
        &self,
        from: &str,
        msg_id: &str,
        payload: SocialPayload,
    ) -> Result<()> {
        let contact = repos::social::get_contact(&self.db, from).await?;
        let name = contact.map(|c| c.name).unwrap_or_else(|| "Contacto".into());
        self.ensure_direct(from, &name, &ts()).await?;
        self.store_message(&dm_id(from), msg_id, from, false, &payload, "received")
            .await
            .map(|_| ())
    }

    async fn apply_group_control(&self, from: &str, payload: SocialPayload) -> Result<()> {
        let me = self.my_id().await?;
        match payload {
            SocialPayload::GroupInvite {
                conversation_id,
                name,
                members,
            } => {
                if repos::social::is_left_group(&self.db, &conversation_id).await? {
                    return Ok(());
                }
                if !members.iter().any(|m| m.id == me) {
                    return Ok(());
                }
                repos::social::insert_conversation(
                    &self.db,
                    &repos::social::ConversationRow {
                        id: conversation_id.clone(),
                        kind: "group".into(),
                        name: sanitize_name(&name),
                        creator_id: from.to_string(),
                        last_message_at: None,
                    },
                    &ts(),
                )
                .await?;
                for m in &members {
                    repos::social::upsert_member(
                        &self.db,
                        &conversation_id,
                        &m.id,
                        &sanitize_name(&m.name),
                    )
                    .await?;
                }
                let roster: Vec<&str> = members.iter().map(|m| m.id.as_str()).collect();
                for existing in repos::social::list_members(&self.db, &conversation_id).await? {
                    if !roster.contains(&existing.peer_id.as_str()) {
                        repos::social::delete_member(&self.db, &conversation_id, &existing.peer_id)
                            .await?;
                    }
                }
                for sess in repos::social::list_group_sessions(&self.db, &conversation_id).await? {
                    if !sess.is_own && !roster.contains(&sess.sender_id.as_str()) {
                        repos::social::delete_group_session(
                            &self.db,
                            &conversation_id,
                            &sess.sender_id,
                        )
                        .await?;
                    }
                }
                if repos::social::get_group_session(&self.db, &conversation_id, &me)
                    .await?
                    .is_some()
                {
                    return Ok(());
                }
                let (session_key, version) = self.rotate_own(&conversation_id).await?;
                self.send_direct(
                    from,
                    &new_id(),
                    &SocialPayload::GroupKey {
                        conversation_id,
                        sender_id: me,
                        session_key,
                        version,
                    },
                )
                .await
            }
            SocialPayload::GroupKey {
                conversation_id,
                sender_id,
                session_key,
                version,
            } => {
                if repos::social::is_left_group(&self.db, &conversation_id).await? {
                    return Ok(());
                }
                let conv = repos::social::get_conversation(&self.db, &conversation_id)
                    .await?
                    .ok_or_else(|| internal("grupo desconocido, se reintentará"))?;
                if sender_id == me {
                    return Ok(());
                }
                let newer =
                    repos::social::get_group_session(&self.db, &conversation_id, &sender_id)
                        .await?
                        .is_none_or(|r| version > r.version);
                if !newer {
                    return Ok(());
                }
                {
                    let _guard = self.ratchet.lock().await;
                    let key = self.key()?;
                    let receiver =
                        GroupReceiver::from_session_key(&session_key).map_err(internal)?;
                    repos::social::upsert_group_session(
                        &self.db,
                        &conversation_id,
                        &sender_id,
                        &receiver.pickle(&key),
                        &seal(&key, session_key.as_bytes()).map_err(internal)?,
                        false,
                        version,
                    )
                    .await?;
                }
                if conv.creator_id == me {
                    self.relay_group_key(&conv.id, &sender_id, &session_key, version, from)
                        .await?;
                }
                Ok(())
            }
            SocialPayload::GroupLeft { conversation_id } => {
                self.on_member_left(from, &conversation_id).await
            }
            SocialPayload::GroupRotate { conversation_id } => {
                if repos::social::is_left_group(&self.db, &conversation_id).await? {
                    return Ok(());
                }
                let conv = repos::social::get_conversation(&self.db, &conversation_id)
                    .await?
                    .ok_or_else(|| internal("grupo desconocido, se reintentará"))?;
                if conv.creator_id != from {
                    return Ok(());
                }
                let (session_key, version) = self.rotate_own(&conversation_id).await?;
                self.send_direct(
                    from,
                    &new_id(),
                    &SocialPayload::GroupKey {
                        conversation_id,
                        sender_id: me,
                        session_key,
                        version,
                    },
                )
                .await
            }
            _ => Ok(()),
        }
    }

    /// Genera una clave de envío nueva para mí en el grupo. Devuelve la clave y su versión.
    async fn rotate_own(&self, conversation_id: &str) -> Result<(String, i64)> {
        let me = self.my_id().await?;
        let _guard = self.ratchet.lock().await;
        let key = self.key()?;
        let version = repos::social::get_group_session(&self.db, conversation_id, &me)
            .await?
            .map_or(0, |r| r.version + 1);
        let sender = GroupSender::new();
        let session_key = sender.session_key();
        repos::social::upsert_group_session(
            &self.db,
            conversation_id,
            &me,
            &sender.pickle(&key),
            &seal(&key, session_key.as_bytes()).map_err(internal)?,
            true,
            version,
        )
        .await?;
        Ok((session_key, version))
    }

    /// Solo el creador procesa salidas: quita al miembro, reparte roster nuevo y rota claves.
    async fn on_member_left(&self, from: &str, conversation_id: &str) -> Result<()> {
        let Some(conv) = repos::social::get_conversation(&self.db, conversation_id).await? else {
            return Ok(());
        };
        let me = self.my_id().await?;
        if conv.creator_id != me || conv.kind != "group" {
            return Ok(());
        }
        let members = repos::social::list_members(&self.db, conversation_id).await?;
        if !members.iter().any(|m| m.peer_id == from) {
            return Ok(());
        }
        repos::social::delete_member(&self.db, conversation_id, from).await?;
        repos::social::delete_group_session(&self.db, conversation_id, from).await?;
        let roster = self.roster(conversation_id).await?;
        let remaining: Vec<String> = roster
            .iter()
            .map(|m| m.id.clone())
            .filter(|id| *id != me)
            .collect();
        for peer in &remaining {
            self.send_direct(
                peer,
                &new_id(),
                &SocialPayload::GroupInvite {
                    conversation_id: conversation_id.to_string(),
                    name: conv.name.clone(),
                    members: roster.clone(),
                },
            )
            .await?;
        }
        let (session_key, version) = self.rotate_own(conversation_id).await?;
        for peer in &remaining {
            self.send_direct(
                peer,
                &new_id(),
                &SocialPayload::GroupKey {
                    conversation_id: conversation_id.to_string(),
                    sender_id: me.clone(),
                    session_key: session_key.clone(),
                    version,
                },
            )
            .await?;
        }
        for peer in &remaining {
            self.send_direct(
                peer,
                &new_id(),
                &SocialPayload::GroupRotate {
                    conversation_id: conversation_id.to_string(),
                },
            )
            .await?;
        }
        Ok(())
    }

    /// Solo el creador reparte claves: reenvía la del emisor a los demás y le envía las que le faltan.
    async fn relay_group_key(
        &self,
        conversation_id: &str,
        sender_id: &str,
        session_key: &str,
        version: i64,
        requester: &str,
    ) -> Result<()> {
        let me = self.my_id().await?;
        let members = repos::social::list_members(&self.db, conversation_id).await?;
        for m in members
            .iter()
            .filter(|m| m.peer_id != me && m.peer_id != sender_id)
        {
            self.send_direct(
                &m.peer_id,
                &new_id(),
                &SocialPayload::GroupKey {
                    conversation_id: conversation_id.to_string(),
                    sender_id: sender_id.to_string(),
                    session_key: session_key.to_string(),
                    version,
                },
            )
            .await?;
        }
        for (known_sender, known_key, known_version) in self.group_keys(conversation_id).await? {
            if known_sender == sender_id {
                continue;
            }
            self.send_direct(
                requester,
                &new_id(),
                &SocialPayload::GroupKey {
                    conversation_id: conversation_id.to_string(),
                    sender_id: known_sender,
                    session_key: known_key,
                    version: known_version,
                },
            )
            .await?;
        }
        Ok(())
    }

    /// Sales del grupo: avisas al creador y borras tu copia social. El creador no puede salir.
    pub async fn leave_group(&self, conversation_id: &str) -> Result<()> {
        let conv = self.conversation_row(conversation_id).await?;
        if conv.kind != "group" {
            return Err(NexusError::validation("solo puedes salir de un grupo"));
        }
        let me = self.my_id().await?;
        if conv.creator_id == me {
            return Err(NexusError::validation(
                "el creador no puede salir: el grupo necesita quien reparta las claves",
            ));
        }
        if !repos::social::list_members(&self.db, conversation_id)
            .await?
            .iter()
            .any(|m| m.peer_id == me)
        {
            return Err(NexusError::NotFound(format!("grupo {conversation_id}")));
        }
        self.send_direct(
            &conv.creator_id,
            &new_id(),
            &SocialPayload::GroupLeft {
                conversation_id: conversation_id.to_string(),
            },
        )
        .await?;
        repos::social::insert_left_group(&self.db, conversation_id, &ts()).await?;
        repos::social::delete_conversation(&self.db, conversation_id).await?;
        repos::activity::record(
            &self.db,
            "social.group_left",
            "social",
            Some(conversation_id),
            &format!("Has salido del grupo: {}", conv.name),
            "user",
            None,
        )
        .await?;
        Ok(())
    }

    async fn on_group(
        &self,
        from: &str,
        msg_id: &str,
        conversation_id: &str,
        wire: &[u8],
    ) -> Result<()> {
        if !repos::social::mark_seen(&self.db, msg_id, &ts()).await? {
            self.send_ack(from, msg_id).await;
            return Ok(());
        }
        let outcome = self.decrypt_group(from, conversation_id, wire).await;
        match outcome {
            Ok(None) => {
                self.send_ack(from, msg_id).await;
                Ok(())
            }
            Ok(Some(payload)) => {
                let stored = match payload {
                    SocialPayload::File {
                        name, mime, data, ..
                    } => {
                        let bytes = base64::engine::general_purpose::STANDARD
                            .decode(data)
                            .map_err(|_| internal("archivo recibido no válido"))?;
                        let meta = self.files.save(&name, &mime, &bytes).await?;
                        SocialPayload::File {
                            name,
                            mime,
                            data: String::new(),
                            file_id: meta.id,
                        }
                    }
                    other => other,
                };
                if let Err(e) = self
                    .store_message(conversation_id, msg_id, from, false, &stored, "received")
                    .await
                {
                    repos::social::unmark_seen(&self.db, msg_id).await?;
                    return Err(e);
                }
                self.send_ack(from, msg_id).await;
                Ok(())
            }
            Err(e) => {
                repos::social::unmark_seen(&self.db, msg_id).await?;
                Err(e)
            }
        }
    }

    /// `Ok(None)`: mensaje descartable (no es de un miembro). `Err`: reintentar más tarde.
    async fn decrypt_group(
        &self,
        from: &str,
        conversation_id: &str,
        wire: &[u8],
    ) -> Result<Option<SocialPayload>> {
        if repos::social::is_left_group(&self.db, conversation_id).await? {
            return Ok(None);
        }
        let conv = repos::social::get_conversation(&self.db, conversation_id)
            .await?
            .ok_or_else(|| internal("grupo desconocido, se reintentará"))?;
        if conv.kind != "group" {
            return Ok(None);
        }
        let members = repos::social::list_members(&self.db, conversation_id).await?;
        if !members.iter().any(|m| m.peer_id == from) {
            return Ok(None);
        }
        let _guard = self.ratchet.lock().await;
        let key = self.key()?;
        let row = repos::social::get_group_session(&self.db, conversation_id, from)
            .await?
            .ok_or_else(|| internal("falta la clave del emisor, se reintentará"))?;
        let mut receiver = GroupReceiver::unpickle(&row.pickle, &key).map_err(internal)?;
        let plain = receiver.decrypt(wire).map_err(internal)?;
        repos::social::update_group_pickle(&self.db, conversation_id, from, &receiver.pickle(&key))
            .await?;
        serde_json::from_slice(&plain).map(Some).map_err(internal)
    }

    /// Entrega lo pendiente que ya toca reintentar. Sin transporte conectado no hace nada.
    pub async fn flush_all(&self) -> Result<()> {
        self.flush(None).await
    }

    /// Reintenta toda la cola ya, sin esperar al backoff (p. ej. al pulsar "sincronizar").
    pub async fn sync_now(&self) -> Result<()> {
        repos::social::make_all_due(&self.db, &ts()).await?;
        self.flush(None).await
    }

    async fn flush(&self, peer: Option<&str>) -> Result<()> {
        let Some(transport) = self.transport() else {
            return Ok(());
        };
        let now = Utc::now();
        let due = repos::social::due_outbox(&self.db, &ts(), peer).await?;
        for row in due {
            if let Err(e) = transport.send(&row.peer_id, row.frame.clone()).await {
                tracing::debug!("entrega social pendiente a {}: {e}", row.peer_id);
            }
            let attempts = row.attempts + 1;
            let next = (now + backoff(attempts))
                .format("%Y-%m-%dT%H:%M:%S%.6fZ")
                .to_string();
            repos::social::reschedule(&self.db, row.seq, attempts, &next).await?;
        }
        let expired_before = (now - Duration::days(OUTBOX_TTL_DAYS))
            .format("%Y-%m-%dT%H:%M:%S%.6fZ")
            .to_string();
        repos::social::expire_outbox(&self.db, &expired_before).await?;
        Ok(())
    }
}

fn message_view(row: repos::social::MessageRow, key: &PickleKey) -> Result<SocialMessage> {
    let payload: SocialPayload =
        serde_json::from_slice(&open(key, &row.body).map_err(internal)?).map_err(internal)?;
    Ok(SocialMessage {
        id: row.id,
        conversation_id: row.conversation_id,
        sender_id: row.sender_id,
        mine: row.mine,
        kind: row.kind,
        payload,
        status: row.status,
        created_at: row.created_at,
    })
}
