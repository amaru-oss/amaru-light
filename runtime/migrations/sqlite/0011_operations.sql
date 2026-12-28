-- Long actions on this machine, such as the install of an agent CLI.
CREATE TABLE operations (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    -- The record that it is for. That one can be deleted later.
    subject TEXT NOT NULL,
    state TEXT NOT NULL,
    started_at TEXT NOT NULL,
    ended_at TEXT,
    -- The last part, without the secrets. Stored at the end.
    output TEXT NOT NULL,
    error_code TEXT,
    error_message TEXT
) STRICT;

-- One at a time for each record.
CREATE UNIQUE INDEX operations_running ON operations (subject) WHERE state = 'running';
