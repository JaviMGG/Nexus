-- NEXUS Vault: gestor de contraseñas. Nunca se guarda texto en claro:
-- * vault_meta: sal Argon2id y "verificador" (texto conocido cifrado) para
--   comprobar la contraseña maestra sin guardarla.
-- * vault_entries.payload: JSON de la entrada cifrado con XChaCha20-Poly1305
--   (nonce de 24 bytes al principio del blob).
-- Solo las marcas de tiempo y el id quedan legibles.

CREATE TABLE IF NOT EXISTS vault_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    salt BLOB NOT NULL,
    verifier BLOB NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS vault_entries (
    id TEXT PRIMARY KEY,
    payload BLOB NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_vault_entries_live ON vault_entries (deleted_at, updated_at);
