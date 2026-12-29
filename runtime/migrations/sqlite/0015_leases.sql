-- The machines that run Steps. This one is always there, the others enroll.
CREATE TABLE hosts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    embedded INTEGER NOT NULL,
    created_at TEXT NOT NULL
) STRICT;

CREATE UNIQUE INDEX hosts_embedded ON hosts (embedded) WHERE embedded;

-- Who may work on an attempt, and until when. A row stays when it ended.
CREATE TABLE leases (
    id TEXT PRIMARY KEY,
    execution_id TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    step TEXT NOT NULL,
    host_id TEXT NOT NULL REFERENCES hosts (id),
    -- Rises with each Lease of the Step. A result needs the current one.
    fencing INTEGER NOT NULL,
    expires_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    ended_at TEXT,
    FOREIGN KEY (execution_id, attempt) REFERENCES attempts (execution_id, number)
        ON DELETE CASCADE,
    UNIQUE (execution_id, step, fencing)
) STRICT;

CREATE UNIQUE INDEX leases_current ON leases (execution_id, attempt) WHERE ended_at IS NULL;
CREATE INDEX leases_due ON leases (expires_at) WHERE ended_at IS NULL;

-- Results that came without the current Lease. They changed nothing, but what
-- they tell of can have happened.
CREATE TABLE stale_results (
    execution_id TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    host_id TEXT NOT NULL REFERENCES hosts (id),
    fencing INTEGER NOT NULL,
    -- JSON.
    outcome TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (execution_id, attempt, host_id, fencing),
    FOREIGN KEY (execution_id, attempt) REFERENCES attempts (execution_id, number)
        ON DELETE CASCADE
) STRICT;
