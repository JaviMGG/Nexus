-- Módulo Social (mensajería E2E P2P). Nada de contenido en claro:
-- * social_identity: clave de transporte (sellada) y cuenta Olm (pickle cifrado).
-- * social_sessions / social_group_sessions: estado criptográfico cifrado (pickles).
-- * social_messages.body: JSON del mensaje sellado con la clave de la bóveda.
-- * social_outbox.frame: frame ya cifrado extremo a extremo, pendiente de entrega.

CREATE TABLE IF NOT EXISTS social_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    salt BLOB NOT NULL,
    verifier BLOB NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS social_identity (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    node_id TEXT NOT NULL,
    node_secret BLOB NOT NULL,
    olm_pickle TEXT NOT NULL,
    name TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS social_contacts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    curve25519 TEXT NOT NULL,
    ed25519 TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS social_sessions (
    peer_id TEXT PRIMARY KEY REFERENCES social_contacts (id) ON DELETE CASCADE,
    pickle TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS social_conversations (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('direct', 'group')),
    name TEXT NOT NULL,
    creator_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    last_message_at TEXT
);

CREATE TABLE IF NOT EXISTS social_members (
    conversation_id TEXT NOT NULL REFERENCES social_conversations (id) ON DELETE CASCADE,
    peer_id TEXT NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (conversation_id, peer_id)
);

CREATE TABLE IF NOT EXISTS social_group_sessions (
    conversation_id TEXT NOT NULL REFERENCES social_conversations (id) ON DELETE CASCADE,
    sender_id TEXT NOT NULL,
    pickle TEXT NOT NULL,
    session_key BLOB NOT NULL,
    is_own INTEGER NOT NULL DEFAULT 0,
    version INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (conversation_id, sender_id)
);

CREATE TABLE IF NOT EXISTS social_left_groups (
    conversation_id TEXT PRIMARY KEY,
    left_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS social_messages (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES social_conversations (id) ON DELETE CASCADE,
    sender_id TEXT NOT NULL,
    mine INTEGER NOT NULL,
    kind TEXT NOT NULL,
    body BLOB NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_social_messages_conv ON social_messages (conversation_id, created_at);

CREATE TABLE IF NOT EXISTS social_outbox (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    msg_id TEXT NOT NULL,
    peer_id TEXT NOT NULL,
    frame BLOB NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE (msg_id, peer_id)
);
CREATE INDEX IF NOT EXISTS idx_social_outbox_peer ON social_outbox (peer_id, next_attempt_at);

CREATE TABLE IF NOT EXISTS social_seen (
    msg_id TEXT PRIMARY KEY,
    created_at TEXT NOT NULL
);
