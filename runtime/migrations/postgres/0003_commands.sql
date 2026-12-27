-- The commands that were done, with the answer the caller got. A caller that
-- sends one again gets that answer. They do not expire.
CREATE TABLE commands (
    operation TEXT NOT NULL,
    key TEXT NOT NULL,
    digest BYTEA NOT NULL,
    -- NULL only inside of the transaction that does the command.
    answer TEXT,
    created_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (operation, key)
);
