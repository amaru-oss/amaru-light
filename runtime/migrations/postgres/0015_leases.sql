-- The machines that run Steps. This one is always there, the others enroll.
CREATE TABLE hosts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    embedded BOOLEAN NOT NULL,
    created_at TIMESTAMPTZ NOT NULL
);

CREATE UNIQUE INDEX hosts_embedded ON hosts (embedded) WHERE embedded;

-- Who may work on an attempt, and until when. A row stays when it ended.
CREATE TABLE leases (
    id TEXT PRIMARY KEY,
    execution_id TEXT NOT NULL,
    attempt BIGINT NOT NULL,
    step TEXT NOT NULL,
    host_id TEXT NOT NULL REFERENCES hosts (id),
    -- Rises with each Lease of the Step. A result needs the current one.
    fencing BIGINT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    ended_at TIMESTAMPTZ,
    FOREIGN KEY (execution_id, attempt) REFERENCES attempts (execution_id, number)
        ON DELETE CASCADE,
    UNIQUE (execution_id, step, fencing)
);

CREATE UNIQUE INDEX leases_current ON leases (execution_id, attempt) WHERE ended_at IS NULL;
CREATE INDEX leases_due ON leases (expires_at) WHERE ended_at IS NULL;

-- Results that came without the current Lease. They changed nothing, but what
-- they tell of can have happened.
CREATE TABLE stale_results (
    execution_id TEXT NOT NULL,
    attempt BIGINT NOT NULL,
    host_id TEXT NOT NULL REFERENCES hosts (id),
    fencing BIGINT NOT NULL,
    -- JSON.
    outcome TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (execution_id, attempt, host_id, fencing),
    FOREIGN KEY (execution_id, attempt) REFERENCES attempts (execution_id, number)
        ON DELETE CASCADE
);
