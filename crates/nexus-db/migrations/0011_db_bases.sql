-- NEXUS Database: nivel "base de datos" por encima de las tablas.
-- Una base (db_bases) agrupa tablas (databases); cada tabla tiene campos,
-- registros y vistas, como hasta ahora.
--
-- Migración de datos: cada tabla existente pasa a ser la única tabla de una
-- base nueva con el mismo id, así no se pierde ningún dato ni relación.

CREATE TABLE IF NOT EXISTS db_bases (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    icon TEXT NOT NULL DEFAULT 'database',
    color TEXT NOT NULL DEFAULT 'blue',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

ALTER TABLE databases ADD COLUMN base_id TEXT REFERENCES db_bases(id);

INSERT INTO db_bases (id, name, description, icon, color, created_at, updated_at, deleted_at)
    SELECT id, name, description, icon, color, created_at, updated_at, deleted_at FROM databases;

UPDATE databases SET base_id = id WHERE base_id IS NULL;

CREATE INDEX IF NOT EXISTS idx_databases_base ON databases (base_id);
