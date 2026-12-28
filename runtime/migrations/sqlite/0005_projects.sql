-- The settings are JSON, as the operator gave them. An id sorts by its time.
CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    repository TEXT NOT NULL,
    revision INTEGER NOT NULL,
    settings TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;

-- GitHub does not tell names apart by their case.
CREATE UNIQUE INDEX projects_repository ON projects (lower(repository));

-- One row: the policy of this Runtime.
CREATE TABLE policy (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    revision INTEGER NOT NULL,
    policy TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;

INSERT INTO policy (id, revision, policy, updated_at) VALUES (1, 1, '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
