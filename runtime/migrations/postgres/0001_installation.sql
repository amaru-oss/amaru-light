-- One row: when this database was made.
CREATE TABLE installation (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    created_at TIMESTAMPTZ NOT NULL
);
INSERT INTO installation (id, created_at) VALUES (1, now());
