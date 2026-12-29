-- One run of a workflow. It keeps its own copy of the graph and the settings it
-- started with, so a later change or deletion of those does not matter to it.
CREATE TABLE executions (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    -- There is no table of tickets yet.
    ticket_id TEXT NOT NULL,
    workflow_id TEXT NOT NULL,
    workflow_version BIGINT NOT NULL,
    -- JSON of the contract, and its digest.
    graph TEXT NOT NULL,
    graph_digest TEXT NOT NULL,
    published_at TIMESTAMPTZ NOT NULL,
    settings TEXT NOT NULL,
    settings_digest TEXT NOT NULL,
    -- Goes up with each change.
    revision BIGINT NOT NULL,
    -- Calculated from the attempts, and stored to find it by.
    state TEXT NOT NULL,
    -- How it ends, once nothing runs any more, and why.
    ending TEXT,
    ending_reason TEXT,
    created_at TIMESTAMPTZ NOT NULL,
    started_at TIMESTAMPTZ,
    ended_at TIMESTAMPTZ
);

CREATE INDEX executions_project ON executions (project_id, id);
CREATE INDEX executions_ticket ON executions (ticket_id, id);

-- The attempts at its Steps, in the order in which they came.
CREATE TABLE attempts (
    execution_id TEXT NOT NULL REFERENCES executions (id) ON DELETE CASCADE,
    number BIGINT NOT NULL,
    step TEXT NOT NULL,
    visit BIGINT NOT NULL,
    attempt BIGINT NOT NULL,
    state TEXT NOT NULL,
    -- JSON: how it ended, or what a join has so far.
    outcome TEXT,
    follows BIGINT,
    stopping BOOLEAN NOT NULL,
    stuck BOOLEAN NOT NULL,
    started_at TIMESTAMPTZ,
    ended_at TIMESTAMPTZ,
    PRIMARY KEY (execution_id, number),
    UNIQUE (execution_id, step, visit, attempt)
);
