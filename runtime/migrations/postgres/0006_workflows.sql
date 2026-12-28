-- The rows that choose a workflow change apart from the settings.
ALTER TABLE projects ADD COLUMN mappings_revision BIGINT NOT NULL DEFAULT 1;

-- Without a project, every project may use it.
CREATE TABLE workflows (
    id TEXT PRIMARY KEY,
    project_id TEXT REFERENCES projects (id),
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    builtin BOOLEAN NOT NULL,
    archived BOOLEAN NOT NULL,
    revision BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX workflows_project ON workflows (project_id);

-- The graph is JSON. What it runs on and its digest are known once it is
-- published, and then the row never changes.
CREATE TABLE workflow_versions (
    workflow_id TEXT NOT NULL REFERENCES workflows (id) ON DELETE CASCADE,
    version BIGINT NOT NULL,
    graph TEXT NOT NULL,
    note TEXT NOT NULL,
    runs_on TEXT,
    digest TEXT,
    published_at TIMESTAMPTZ,
    PRIMARY KEY (workflow_id, version),
    CHECK ((digest IS NULL) = (published_at IS NULL))
);

CREATE UNIQUE INDEX workflow_drafts ON workflow_versions (workflow_id) WHERE published_at IS NULL;

CREATE TABLE workflow_mappings (
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    position BIGINT NOT NULL,
    item TEXT NOT NULL,
    label TEXT,
    workflow_id TEXT NOT NULL REFERENCES workflows (id),
    PRIMARY KEY (project_id, position)
);

CREATE INDEX workflow_mappings_workflow ON workflow_mappings (workflow_id);
