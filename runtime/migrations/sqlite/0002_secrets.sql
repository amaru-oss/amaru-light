-- Secrets, sealed with a key that is not in this database.
CREATE TABLE secrets (
    name TEXT PRIMARY KEY,
    key_id TEXT NOT NULL,
    sealed BLOB NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;
