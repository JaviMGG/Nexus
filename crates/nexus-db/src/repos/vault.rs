//! Repositorio de la bóveda. Opera solo con blobs cifrados; el cifrado vive en nexus-services.

use nexus_core::{NexusError, Result};
use sqlx::Row;

use crate::{Db, DbResultExt};

pub struct VaultMetaRow {
    pub salt: Vec<u8>,
    pub verifier: Vec<u8>,
}

pub struct VaultRow {
    pub id: String,
    pub payload: Vec<u8>,
    pub created_at: String,
    pub updated_at: String,
}

pub async fn get_meta(db: &Db) -> Result<Option<VaultMetaRow>> {
    let row = sqlx::query("SELECT salt, verifier FROM vault_meta WHERE id = 1")
        .fetch_optional(&db.pool)
        .await
        .db()?;
    row.map(|r| {
        Ok(VaultMetaRow {
            salt: r.try_get("salt").db()?,
            verifier: r.try_get("verifier").db()?,
        })
    })
    .transpose()
}

pub async fn insert_meta(db: &Db, salt: &[u8], verifier: &[u8], now: &str) -> Result<()> {
    sqlx::query("INSERT INTO vault_meta (id, salt, verifier, created_at) VALUES (1, ?, ?, ?)")
        .bind(salt)
        .bind(verifier)
        .bind(now)
        .execute(&db.pool)
        .await
        .db()?;
    Ok(())
}

fn row_from(r: &sqlx::sqlite::SqliteRow) -> Result<VaultRow> {
    Ok(VaultRow {
        id: r.try_get("id").db()?,
        payload: r.try_get("payload").db()?,
        created_at: r.try_get("created_at").db()?,
        updated_at: r.try_get("updated_at").db()?,
    })
}

pub async fn list(db: &Db) -> Result<Vec<VaultRow>> {
    let rows = sqlx::query(
        "SELECT id, payload, created_at, updated_at FROM vault_entries WHERE deleted_at IS NULL ORDER BY updated_at DESC",
    )
    .fetch_all(&db.pool)
    .await
    .db()?;
    rows.iter().map(row_from).collect()
}

pub async fn get(db: &Db, id: &str) -> Result<Option<VaultRow>> {
    let row = sqlx::query(
        "SELECT id, payload, created_at, updated_at FROM vault_entries WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(&db.pool)
    .await
    .db()?;
    row.as_ref().map(row_from).transpose()
}

pub async fn insert(db: &Db, id: &str, payload: &[u8], now: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO vault_entries (id, payload, created_at, updated_at) VALUES (?, ?, ?, ?)",
    )
    .bind(id)
    .bind(payload)
    .bind(now)
    .bind(now)
    .execute(&db.pool)
    .await
    .db()?;
    Ok(())
}

pub async fn update_payload(db: &Db, id: &str, payload: &[u8], now: &str) -> Result<()> {
    let res = sqlx::query(
        "UPDATE vault_entries SET payload = ?, updated_at = ? WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(payload)
    .bind(now)
    .bind(id)
    .execute(&db.pool)
    .await
    .db()?;
    if res.rows_affected() == 0 {
        return Err(NexusError::not_found("entrada de bóveda", id));
    }
    Ok(())
}

pub async fn soft_delete(db: &Db, id: &str, now: &str) -> Result<()> {
    let res =
        sqlx::query("UPDATE vault_entries SET deleted_at = ? WHERE id = ? AND deleted_at IS NULL")
            .bind(now)
            .bind(id)
            .execute(&db.pool)
            .await
            .db()?;
    if res.rows_affected() == 0 {
        return Err(NexusError::not_found("entrada de bóveda", id));
    }
    Ok(())
}
