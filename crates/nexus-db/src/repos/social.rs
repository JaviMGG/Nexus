//! Repositorio del módulo Social. Solo guarda blobs y pickles cifrados; el cifrado vive en nexus-services.

use nexus_core::Result;
use sqlx::Row;

use crate::{Db, DbResultExt};

pub struct IdentityRow {
    pub node_id: String,
    pub node_secret: Vec<u8>,
    pub olm_pickle: String,
    pub name: String,
}

pub struct ContactRow {
    pub id: String,
    pub name: String,
    pub curve25519: String,
    pub ed25519: String,
    pub created_at: String,
}

pub struct ConversationRow {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub creator_id: String,
    pub last_message_at: Option<String>,
}

pub struct MemberRow {
    pub peer_id: String,
    pub name: String,
}

pub struct GroupSessionRow {
    pub sender_id: String,
    pub pickle: String,
    pub session_key: Vec<u8>,
    pub is_own: bool,
    pub version: i64,
}

pub struct MessageRow {
    pub id: String,
    pub conversation_id: String,
    pub sender_id: String,
    pub mine: bool,
    pub kind: String,
    pub body: Vec<u8>,
    pub status: String,
    pub created_at: String,
}

pub struct OutboxRow {
    pub seq: i64,
    pub msg_id: String,
    pub peer_id: String,
    pub frame: Vec<u8>,
    pub attempts: i64,
}

pub async fn get_identity(db: &Db) -> Result<Option<IdentityRow>> {
    let row = sqlx::query(
        "SELECT node_id, node_secret, olm_pickle, name FROM social_identity WHERE id = 1",
    )
    .fetch_optional(&db.pool)
    .await
    .db()?;
    row.map(|r| {
        Ok(IdentityRow {
            node_id: r.try_get("node_id").db()?,
            node_secret: r.try_get("node_secret").db()?,
            olm_pickle: r.try_get("olm_pickle").db()?,
            name: r.try_get("name").db()?,
        })
    })
    .transpose()
}

pub struct MetaRow {
    pub salt: Vec<u8>,
    pub verifier: Vec<u8>,
}

pub async fn get_meta(db: &Db) -> Result<Option<MetaRow>> {
    let row = sqlx::query("SELECT salt, verifier FROM social_meta WHERE id = 1")
        .fetch_optional(&db.pool)
        .await
        .db()?;
    row.map(|r| {
        Ok(MetaRow {
            salt: r.try_get("salt").db()?,
            verifier: r.try_get("verifier").db()?,
        })
    })
    .transpose()
}

pub async fn insert_meta(db: &Db, salt: &[u8], verifier: &[u8], now: &str) -> Result<()> {
    sqlx::query("INSERT INTO social_meta (id, salt, verifier, created_at) VALUES (1, ?, ?, ?)")
        .bind(salt)
        .bind(verifier)
        .bind(now)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

pub async fn update_meta(db: &Db, salt: &[u8], wrapped_key: &[u8]) -> Result<()> {
    sqlx::query("UPDATE social_meta SET salt = ?, verifier = ? WHERE id = 1")
        .bind(salt)
        .bind(wrapped_key)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

pub async fn insert_identity(
    db: &Db,
    node_id: &str,
    secret: &[u8],
    pickle: &str,
    name: &str,
    now: &str,
) -> Result<()> {
    sqlx::query("INSERT INTO social_identity (id, node_id, node_secret, olm_pickle, name, created_at) VALUES (1, ?, ?, ?, ?, ?)")
        .bind(node_id)
        .bind(secret)
        .bind(pickle)
        .bind(name)
        .bind(now)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

pub async fn update_olm_pickle(db: &Db, pickle: &str) -> Result<()> {
    sqlx::query("UPDATE social_identity SET olm_pickle = ? WHERE id = 1")
        .bind(pickle)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

fn contact_from(r: &sqlx::sqlite::SqliteRow) -> Result<ContactRow> {
    Ok(ContactRow {
        id: r.try_get("id").db()?,
        name: r.try_get("name").db()?,
        curve25519: r.try_get("curve25519").db()?,
        ed25519: r.try_get("ed25519").db()?,
        created_at: r.try_get("created_at").db()?,
    })
}

pub async fn get_contact(db: &Db, id: &str) -> Result<Option<ContactRow>> {
    let row = sqlx::query(
        "SELECT id, name, curve25519, ed25519, created_at FROM social_contacts WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&db.pool)
    .await
    .db()?;
    row.as_ref().map(contact_from).transpose()
}

pub async fn list_contacts(db: &Db) -> Result<Vec<ContactRow>> {
    let rows = sqlx::query("SELECT id, name, curve25519, ed25519, created_at FROM social_contacts ORDER BY name COLLATE NOCASE")
        .fetch_all(&db.pool)
        .await
        .db()?;
    rows.iter().map(contact_from).collect()
}

pub async fn upsert_contact(db: &Db, c: &ContactRow) -> Result<()> {
    sqlx::query(
        "INSERT INTO social_contacts (id, name, curve25519, ed25519, created_at) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, curve25519 = excluded.curve25519, ed25519 = excluded.ed25519",
    )
    .bind(&c.id)
    .bind(&c.name)
    .bind(&c.curve25519)
    .bind(&c.ed25519)
    .bind(&c.created_at)
    .execute(&db.pool)
    .await
    .db()?;
    Ok(())
}

pub async fn get_session(db: &Db, peer_id: &str) -> Result<Option<String>> {
    let row = sqlx::query("SELECT pickle FROM social_sessions WHERE peer_id = ?")
        .bind(peer_id)
        .fetch_optional(&db.pool)
        .await
        .db()?;
    row.map(|r| r.try_get("pickle").db()).transpose()
}

pub async fn upsert_session(db: &Db, peer_id: &str, pickle: &str, now: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO social_sessions (peer_id, pickle, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(peer_id) DO UPDATE SET pickle = excluded.pickle, updated_at = excluded.updated_at",
    )
    .bind(peer_id)
    .bind(pickle)
    .bind(now)
    .execute(&db.pool)
    .await
    .db()?;
    Ok(())
}

fn conversation_from(r: &sqlx::sqlite::SqliteRow) -> Result<ConversationRow> {
    Ok(ConversationRow {
        id: r.try_get("id").db()?,
        kind: r.try_get("kind").db()?,
        name: r.try_get("name").db()?,
        creator_id: r.try_get("creator_id").db()?,
        last_message_at: r.try_get("last_message_at").db()?,
    })
}

pub async fn get_conversation(db: &Db, id: &str) -> Result<Option<ConversationRow>> {
    let row = sqlx::query(
        "SELECT id, kind, name, creator_id, last_message_at FROM social_conversations WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&db.pool)
    .await
    .db()?;
    row.as_ref().map(conversation_from).transpose()
}

pub async fn list_conversations(db: &Db) -> Result<Vec<ConversationRow>> {
    let rows = sqlx::query(
        "SELECT id, kind, name, creator_id, last_message_at FROM social_conversations
         ORDER BY COALESCE(last_message_at, created_at) DESC",
    )
    .fetch_all(&db.pool)
    .await
    .db()?;
    rows.iter().map(conversation_from).collect()
}

pub async fn insert_conversation(db: &Db, c: &ConversationRow, now: &str) -> Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO social_conversations (id, kind, name, creator_id, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&c.id)
    .bind(&c.kind)
    .bind(&c.name)
    .bind(&c.creator_id)
    .bind(now)
    .execute(&db.pool)
    .await
    .db()?;
    Ok(())
}

pub async fn touch_conversation(db: &Db, id: &str, now: &str) -> Result<()> {
    sqlx::query("UPDATE social_conversations SET last_message_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

pub async fn list_members(db: &Db, conversation_id: &str) -> Result<Vec<MemberRow>> {
    let rows = sqlx::query("SELECT peer_id, name FROM social_members WHERE conversation_id = ? ORDER BY name COLLATE NOCASE")
        .bind(conversation_id)
        .fetch_all(&db.pool)
        .await
        .db()?;
    rows.iter()
        .map(|r| {
            Ok(MemberRow {
                peer_id: r.try_get("peer_id").db()?,
                name: r.try_get("name").db()?,
            })
        })
        .collect()
}

pub async fn upsert_member(
    db: &Db,
    conversation_id: &str,
    peer_id: &str,
    name: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO social_members (conversation_id, peer_id, name) VALUES (?, ?, ?)
         ON CONFLICT(conversation_id, peer_id) DO UPDATE SET name = excluded.name",
    )
    .bind(conversation_id)
    .bind(peer_id)
    .bind(name)
    .execute(&db.pool)
    .await
    .db()?;
    Ok(())
}

pub async fn get_group_session(
    db: &Db,
    conversation_id: &str,
    sender_id: &str,
) -> Result<Option<GroupSessionRow>> {
    let row = sqlx::query(
        "SELECT sender_id, pickle, session_key, is_own, version FROM social_group_sessions WHERE conversation_id = ? AND sender_id = ?",
    )
    .bind(conversation_id)
    .bind(sender_id)
    .fetch_optional(&db.pool)
    .await
    .db()?;
    row.map(|r| {
        Ok(GroupSessionRow {
            sender_id: r.try_get("sender_id").db()?,
            pickle: r.try_get("pickle").db()?,
            session_key: r.try_get("session_key").db()?,
            is_own: r.try_get::<i64, _>("is_own").db()? != 0,
            version: r.try_get("version").db()?,
        })
    })
    .transpose()
}

pub async fn list_group_sessions(db: &Db, conversation_id: &str) -> Result<Vec<GroupSessionRow>> {
    let rows = sqlx::query(
        "SELECT sender_id, pickle, session_key, is_own, version FROM social_group_sessions WHERE conversation_id = ?",
    )
    .bind(conversation_id)
    .fetch_all(&db.pool)
    .await
    .db()?;
    rows.iter()
        .map(|r| {
            Ok(GroupSessionRow {
                sender_id: r.try_get("sender_id").db()?,
                pickle: r.try_get("pickle").db()?,
                session_key: r.try_get("session_key").db()?,
                is_own: r.try_get::<i64, _>("is_own").db()? != 0,
                version: r.try_get("version").db()?,
            })
        })
        .collect()
}

pub async fn upsert_group_session(
    db: &Db,
    conversation_id: &str,
    sender_id: &str,
    pickle: &str,
    session_key: &[u8],
    is_own: bool,
    version: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO social_group_sessions (conversation_id, sender_id, pickle, session_key, is_own, version) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(conversation_id, sender_id) DO UPDATE SET pickle = excluded.pickle, session_key = excluded.session_key, is_own = excluded.is_own, version = excluded.version",
    )
    .bind(conversation_id)
    .bind(sender_id)
    .bind(pickle)
    .bind(session_key)
    .bind(is_own as i64)
    .bind(version)
    .execute(&db.pool)
    .await
    .db()?;
    Ok(())
}

pub async fn delete_group_session(db: &Db, conversation_id: &str, sender_id: &str) -> Result<()> {
    sqlx::query("DELETE FROM social_group_sessions WHERE conversation_id = ? AND sender_id = ?")
        .bind(conversation_id)
        .bind(sender_id)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

pub async fn delete_member(db: &Db, conversation_id: &str, peer_id: &str) -> Result<()> {
    sqlx::query("DELETE FROM social_members WHERE conversation_id = ? AND peer_id = ?")
        .bind(conversation_id)
        .bind(peer_id)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

pub async fn delete_conversation(db: &Db, id: &str) -> Result<()> {
    sqlx::query("DELETE FROM social_conversations WHERE id = ?")
        .bind(id)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

pub async fn insert_left_group(db: &Db, conversation_id: &str, now: &str) -> Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO social_left_groups (conversation_id, left_at) VALUES (?, ?)",
    )
    .bind(conversation_id)
    .bind(now)
    .execute(&db.pool)
    .await
    .db()?;
    Ok(())
}

pub async fn is_left_group(db: &Db, conversation_id: &str) -> Result<bool> {
    let row = sqlx::query("SELECT COUNT(*) AS n FROM social_left_groups WHERE conversation_id = ?")
        .bind(conversation_id)
        .fetch_one(&db.pool)
        .await
        .db()?;
    Ok(row.try_get::<i64, _>("n").db()? > 0)
}

pub async fn update_group_pickle(
    db: &Db,
    conversation_id: &str,
    sender_id: &str,
    pickle: &str,
) -> Result<()> {
    sqlx::query(
        "UPDATE social_group_sessions SET pickle = ? WHERE conversation_id = ? AND sender_id = ?",
    )
    .bind(pickle)
    .bind(conversation_id)
    .bind(sender_id)
    .execute(&db.pool)
    .await
    .db()?;
    Ok(())
}

fn message_from(r: &sqlx::sqlite::SqliteRow) -> Result<MessageRow> {
    Ok(MessageRow {
        id: r.try_get("id").db()?,
        conversation_id: r.try_get("conversation_id").db()?,
        sender_id: r.try_get("sender_id").db()?,
        mine: r.try_get::<i64, _>("mine").db()? != 0,
        kind: r.try_get("kind").db()?,
        body: r.try_get("body").db()?,
        status: r.try_get("status").db()?,
        created_at: r.try_get("created_at").db()?,
    })
}

pub async fn insert_message(db: &Db, m: &MessageRow) -> Result<()> {
    sqlx::query(
        "INSERT INTO social_messages (id, conversation_id, sender_id, mine, kind, body, status, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&m.id)
    .bind(&m.conversation_id)
    .bind(&m.sender_id)
    .bind(m.mine as i64)
    .bind(&m.kind)
    .bind(&m.body)
    .bind(&m.status)
    .bind(&m.created_at)
    .execute(&db.pool)
    .await
    .db()?;
    Ok(())
}

pub async fn get_message(db: &Db, id: &str) -> Result<Option<MessageRow>> {
    let row = sqlx::query(
        "SELECT id, conversation_id, sender_id, mine, kind, body, status, created_at FROM social_messages WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&db.pool)
    .await
    .db()?;
    row.as_ref().map(message_from).transpose()
}

pub async fn list_messages(db: &Db, conversation_id: &str, limit: i64) -> Result<Vec<MessageRow>> {
    let rows = sqlx::query(
        "SELECT * FROM (SELECT id, conversation_id, sender_id, mine, kind, body, status, created_at, rowid AS rid
           FROM social_messages WHERE conversation_id = ? ORDER BY created_at DESC, rowid DESC LIMIT ?)
         ORDER BY created_at ASC, rid ASC",
    )
    .bind(conversation_id)
    .bind(limit)
    .fetch_all(&db.pool)
    .await
    .db()?;
    rows.iter().map(message_from).collect()
}

pub async fn set_message_status(db: &Db, id: &str, status: &str) -> Result<()> {
    sqlx::query("UPDATE social_messages SET status = ? WHERE id = ?")
        .bind(status)
        .bind(id)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

pub async fn enqueue(db: &Db, msg_id: &str, peer_id: &str, frame: &[u8], now: &str) -> Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO social_outbox (msg_id, peer_id, frame, attempts, next_attempt_at, created_at) VALUES (?, ?, ?, 0, ?, ?)",
    )
    .bind(msg_id)
    .bind(peer_id)
    .bind(frame)
    .bind(now)
    .bind(now)
    .execute(&db.pool)
    .await
    .db()?;
    Ok(())
}

pub async fn due_outbox(db: &Db, now: &str, peer_id: Option<&str>) -> Result<Vec<OutboxRow>> {
    let rows = match peer_id {
        Some(peer) => sqlx::query(
            "SELECT seq, msg_id, peer_id, frame, attempts FROM social_outbox
             WHERE peer_id = ? AND next_attempt_at <= ? ORDER BY seq",
        )
        .bind(peer)
        .bind(now)
        .fetch_all(&db.pool)
        .await
        .db()?,
        None => sqlx::query(
            "SELECT seq, msg_id, peer_id, frame, attempts FROM social_outbox
             WHERE next_attempt_at <= ? ORDER BY seq LIMIT 200",
        )
        .bind(now)
        .fetch_all(&db.pool)
        .await
        .db()?,
    };
    rows.iter()
        .map(|r| {
            Ok(OutboxRow {
                seq: r.try_get("seq").db()?,
                msg_id: r.try_get("msg_id").db()?,
                peer_id: r.try_get("peer_id").db()?,
                frame: r.try_get("frame").db()?,
                attempts: r.try_get("attempts").db()?,
            })
        })
        .collect()
}

pub async fn make_all_due(db: &Db, now: &str) -> Result<()> {
    sqlx::query("UPDATE social_outbox SET next_attempt_at = ?")
        .bind(now)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

pub async fn reschedule(db: &Db, seq: i64, attempts: i64, next_attempt_at: &str) -> Result<()> {
    sqlx::query("UPDATE social_outbox SET attempts = ?, next_attempt_at = ? WHERE seq = ?")
        .bind(attempts)
        .bind(next_attempt_at)
        .bind(seq)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

/// Borra la entrega confirmada y devuelve cuántas entregas pendientes quedan para ese mensaje.
pub async fn ack(db: &Db, msg_id: &str, peer_id: &str) -> Result<i64> {
    sqlx::query("DELETE FROM social_outbox WHERE msg_id = ? AND peer_id = ?")
        .bind(msg_id)
        .bind(peer_id)
        .execute(&db.pool)
        .await
        .db()?;
    let row = sqlx::query("SELECT COUNT(*) AS n FROM social_outbox WHERE msg_id = ?")
        .bind(msg_id)
        .fetch_one(&db.pool)
        .await
        .db()?;
    row.try_get("n").db()
}

pub async fn expire_outbox(db: &Db, created_before: &str) -> Result<u64> {
    let res = sqlx::query("DELETE FROM social_outbox WHERE created_at < ?")
        .bind(created_before)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(res.rows_affected())
}

/// Marca un mensaje recibido. Devuelve false si ya se había procesado (duplicado).
pub async fn mark_seen(db: &Db, msg_id: &str, now: &str) -> Result<bool> {
    let res = sqlx::query("INSERT OR IGNORE INTO social_seen (msg_id, created_at) VALUES (?, ?)")
        .bind(msg_id)
        .bind(now)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(res.rows_affected() == 1)
}

pub async fn unmark_seen(db: &Db, msg_id: &str) -> Result<()> {
    sqlx::query("DELETE FROM social_seen WHERE msg_id = ?")
        .bind(msg_id)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}
