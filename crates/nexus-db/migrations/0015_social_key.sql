-- Clave aleatoria por instalación para cifrar en reposo la identidad de Social (sin contraseña).
CREATE TABLE IF NOT EXISTS social_key (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    dek BLOB NOT NULL,
    created_at TEXT NOT NULL
);
