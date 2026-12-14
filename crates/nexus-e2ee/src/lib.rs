//! Criptografía de extremo a extremo para el módulo Social.
//!
//! Crate sin IO: no abre sockets ni toca la base de datos. Envuelve `vodozemac`:
//! - 1:1 con Olm (X3DH-like + Double Ratchet) en [`Identity`] y [`PairSession`].
//! - Grupos con Megolm (sender keys) en [`GroupSender`] y [`GroupReceiver`].
//!
//! Los picklers se cifran con una clave de 32 bytes que debe venir del Vault
//! (Argon2id + XChaCha20); este crate nunca guarda nada en claro.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use vodozemac::megolm::{
    GroupSession, GroupSessionPickle, InboundGroupSession, InboundGroupSessionPickle,
    MegolmMessage, SessionConfig as MegolmConfig, SessionKey,
};
use vodozemac::olm::{
    Account, AccountPickle, InboundCreationResult, OlmMessage, Session, SessionConfig,
    SessionPickle,
};
use vodozemac::Curve25519PublicKey;

pub type PickleKey = [u8; 32];

const NONCE_LEN: usize = 24;

/// Cifrado en reposo (XChaCha20-Poly1305, nonce aleatorio prefijado) para datos que
/// NEXUS guarda en SQLite: cuerpos de mensaje, claves privadas de iroh, etc.
pub fn seal(key: &PickleKey, plain: &[u8]) -> Result<Vec<u8>> {
    use chacha20poly1305::aead::{Aead, KeyInit};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};
    use rand::RngCore;
    let cipher = XChaCha20Poly1305::new(key.into());
    let mut nonce = [0u8; NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let ct = cipher
        .encrypt(XNonce::from_slice(&nonce), plain)
        .map_err(|_| E2eeError::Decryption)?;
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn open(key: &PickleKey, blob: &[u8]) -> Result<Vec<u8>> {
    use chacha20poly1305::aead::{Aead, KeyInit};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};
    if blob.len() <= NONCE_LEN {
        return Err(E2eeError::InvalidMessage);
    }
    let cipher = XChaCha20Poly1305::new(key.into());
    let (nonce, ct) = blob.split_at(NONCE_LEN);
    cipher
        .decrypt(XNonce::from_slice(nonce), ct)
        .map_err(|_| E2eeError::Decryption)
}

#[derive(Debug, Error)]
pub enum E2eeError {
    #[error("clave pública inválida")]
    InvalidKey,
    #[error("mensaje cifrado inválido")]
    InvalidMessage,
    #[error("no se pudo descifrar el mensaje")]
    Decryption,
    #[error("sesión no válida para este mensaje")]
    SessionMismatch,
    #[error("no se pudo restaurar el estado cifrado")]
    Unpickle,
}

pub type Result<T> = std::result::Result<T, E2eeError>;

/// Claves públicas de una identidad, en base64. Son las que se intercambian en la invitación.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicIdentity {
    pub curve25519: String,
    pub ed25519: String,
}

const WIRE_PREKEY: u8 = 0;
const WIRE_NORMAL: u8 = 1;

/// Identidad de un dispositivo: cuenta Olm (claves de identidad + one-time keys).
pub struct Identity {
    account: Account,
}

impl Identity {
    pub fn new() -> Self {
        Self {
            account: Account::new(),
        }
    }

    pub fn public_identity(&self) -> PublicIdentity {
        let keys = self.account.identity_keys();
        PublicIdentity {
            curve25519: keys.curve25519.to_base64(),
            ed25519: keys.ed25519.to_base64(),
        }
    }

    /// Genera `count` claves de un solo uso y las marca como publicadas.
    /// Devuelve solo las no publicadas antes, para subirlas al buzón de pre-keys.
    pub fn generate_one_time_keys(&mut self, count: usize) -> Vec<String> {
        self.account.generate_one_time_keys(count);
        let fresh: Vec<String> = self
            .account
            .one_time_keys()
            .values()
            .map(|k| k.to_base64())
            .collect();
        self.account.mark_keys_as_published();
        fresh
    }

    pub fn pickle(&self, key: &PickleKey) -> String {
        self.account.pickle().encrypt(key)
    }

    pub fn unpickle(encrypted: &str, key: &PickleKey) -> Result<Self> {
        let pickle =
            AccountPickle::from_encrypted(encrypted, key).map_err(|_| E2eeError::Unpickle)?;
        Ok(Self {
            account: Account::from(pickle),
        })
    }
}

impl Default for Identity {
    fn default() -> Self {
        Self::new()
    }
}

/// Sesión Olm 1:1. Todos los mensajes viajan con un byte de tipo (prekey / normal).
pub struct PairSession {
    session: Session,
}

impl PairSession {
    /// Inicia la sesión con el peer usando una de sus claves de un solo uso.
    /// El primer `encrypt` produce un mensaje de tipo prekey.
    pub fn outbound(
        identity: &Identity,
        peer: &PublicIdentity,
        one_time_key: &str,
    ) -> Result<Self> {
        let peer_identity = parse_curve(&peer.curve25519)?;
        let otk = parse_curve(one_time_key)?;
        let session = identity
            .account
            .create_outbound_session(SessionConfig::version_1(), peer_identity, otk)
            .map_err(|_| E2eeError::InvalidKey)?;
        Ok(Self { session })
    }

    /// Acepta una sesión entrante a partir del primer mensaje (prekey) del peer.
    /// Devuelve la sesión y el texto plano de ese primer mensaje.
    pub fn inbound(
        identity: &mut Identity,
        peer: &PublicIdentity,
        wire: &[u8],
    ) -> Result<(Self, Vec<u8>)> {
        let (kind, body) = split_wire(wire)?;
        if kind != WIRE_PREKEY {
            return Err(E2eeError::SessionMismatch);
        }
        let peer_identity = parse_curve(&peer.curve25519)?;
        let prekey = match OlmMessage::from_parts(kind_olm(kind), body)
            .map_err(|_| E2eeError::InvalidMessage)?
        {
            OlmMessage::PreKey(p) => p,
            OlmMessage::Normal(_) => return Err(E2eeError::SessionMismatch),
        };
        let InboundCreationResult { session, plaintext } = identity
            .account
            .create_inbound_session(SessionConfig::version_1(), peer_identity, &prekey)
            .map_err(|_| E2eeError::Decryption)?;
        Ok((Self { session }, plaintext))
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let msg = self
            .session
            .encrypt(plaintext)
            .map_err(|_| E2eeError::Decryption)?;
        let (kind, body) = msg.to_parts();
        let mut out = Vec::with_capacity(body.len() + 1);
        out.push(kind as u8);
        out.extend_from_slice(&body);
        Ok(out)
    }

    pub fn decrypt(&mut self, wire: &[u8]) -> Result<Vec<u8>> {
        let (kind, body) = split_wire(wire)?;
        let msg =
            OlmMessage::from_parts(kind_olm(kind), body).map_err(|_| E2eeError::InvalidMessage)?;
        self.session
            .decrypt(&msg)
            .map_err(|_| E2eeError::Decryption)
    }

    pub fn pickle(&self, key: &PickleKey) -> String {
        self.session.pickle().encrypt(key)
    }

    pub fn unpickle(encrypted: &str, key: &PickleKey) -> Result<Self> {
        let pickle =
            SessionPickle::from_encrypted(encrypted, key).map_err(|_| E2eeError::Unpickle)?;
        Ok(Self {
            session: Session::from(pickle),
        })
    }
}

/// Emisor de un grupo (sender key Megolm). Su `session_key()` se envía a cada miembro
/// dentro de una sesión Olm, nunca en claro.
pub struct GroupSender {
    session: GroupSession,
}

impl GroupSender {
    pub fn new() -> Self {
        Self {
            session: GroupSession::new(MegolmConfig::version_1()),
        }
    }

    pub fn session_key(&self) -> String {
        self.session.session_key().to_base64()
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Vec<u8> {
        self.session.encrypt(plaintext).to_bytes()
    }

    pub fn pickle(&self, key: &PickleKey) -> String {
        self.session.pickle().encrypt(key)
    }

    pub fn unpickle(encrypted: &str, key: &PickleKey) -> Result<Self> {
        let pickle =
            GroupSessionPickle::from_encrypted(encrypted, key).map_err(|_| E2eeError::Unpickle)?;
        Ok(Self {
            session: GroupSession::from(pickle),
        })
    }
}

impl Default for GroupSender {
    fn default() -> Self {
        Self::new()
    }
}

/// Receptor de la sender key de un miembro.
pub struct GroupReceiver {
    session: InboundGroupSession,
}

impl GroupReceiver {
    pub fn from_session_key(session_key: &str) -> Result<Self> {
        let key = SessionKey::from_base64(session_key).map_err(|_| E2eeError::InvalidKey)?;
        Ok(Self {
            session: InboundGroupSession::new(&key, MegolmConfig::version_1()),
        })
    }

    pub fn decrypt(&mut self, wire: &[u8]) -> Result<Vec<u8>> {
        let msg = MegolmMessage::from_bytes(wire).map_err(|_| E2eeError::InvalidMessage)?;
        self.session
            .decrypt(&msg)
            .map(|d| d.plaintext)
            .map_err(|_| E2eeError::Decryption)
    }

    pub fn pickle(&self, key: &PickleKey) -> String {
        self.session.pickle().encrypt(key)
    }

    pub fn unpickle(encrypted: &str, key: &PickleKey) -> Result<Self> {
        let pickle = InboundGroupSessionPickle::from_encrypted(encrypted, key)
            .map_err(|_| E2eeError::Unpickle)?;
        Ok(Self {
            session: InboundGroupSession::from(pickle),
        })
    }
}

fn parse_curve(b64: &str) -> Result<Curve25519PublicKey> {
    Curve25519PublicKey::from_base64(b64).map_err(|_| E2eeError::InvalidKey)
}

/// `true` si el mensaje Olm es un prekey (primer mensaje de una sesión).
pub fn is_prekey(wire: &[u8]) -> bool {
    wire.first() == Some(&WIRE_PREKEY)
}

fn split_wire(wire: &[u8]) -> Result<(u8, &[u8])> {
    match wire.split_first() {
        Some((&k, body)) if k == WIRE_PREKEY || k == WIRE_NORMAL => Ok((k, body)),
        _ => Err(E2eeError::InvalidMessage),
    }
}

fn kind_olm(kind: u8) -> usize {
    kind as usize
}
