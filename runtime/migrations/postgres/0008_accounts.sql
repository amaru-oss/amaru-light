-- The agent CLIs that Runtime can start. What the operator set is JSON.
CREATE TABLE agent_drivers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    revision BIGINT NOT NULL,
    kind TEXT NOT NULL,
    settings TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL
);

-- A sign-in of an agent CLI. No credential is here.
CREATE TABLE accounts (
    id TEXT PRIMARY KEY,
    driver_id TEXT NOT NULL REFERENCES agent_drivers (id),
    name TEXT NOT NULL,
    method TEXT NOT NULL,
    revision BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX accounts_driver ON accounts (driver_id);

-- The only projects that an account is for. One without a row here is for any,
-- so a project with a row is not deleted: the last one would open its account.
CREATE TABLE account_projects (
    account_id TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects (id),
    PRIMARY KEY (account_id, project_id)
);

CREATE INDEX account_projects_project ON account_projects (project_id);
