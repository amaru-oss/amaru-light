-- What the operator wrote about a profile is JSON. The columns and the tables
-- have the records that it names, so that none of them is deleted.
CREATE TABLE profiles (
    id TEXT PRIMARY KEY,
    role_id TEXT NOT NULL REFERENCES roles (id),
    driver_id TEXT NOT NULL REFERENCES agent_drivers (id),
    account_id TEXT REFERENCES accounts (id),
    revision INTEGER NOT NULL,
    profile TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;

CREATE INDEX profiles_role ON profiles (role_id);
CREATE INDEX profiles_driver ON profiles (driver_id);
CREATE INDEX profiles_account ON profiles (account_id);

CREATE TABLE profile_resources (
    profile_id TEXT NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    resource_id TEXT NOT NULL REFERENCES resources (id),
    PRIMARY KEY (profile_id, resource_id)
) STRICT;

CREATE INDEX profile_resources_resource ON profile_resources (resource_id);

-- The projects that a choice of a resource is only for.
CREATE TABLE profile_projects (
    profile_id TEXT NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects (id),
    PRIMARY KEY (profile_id, project_id)
) STRICT;

CREATE INDEX profile_projects_project ON profile_projects (project_id);
