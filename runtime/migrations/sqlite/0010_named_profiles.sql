-- The settings of a project are JSON, and so is a graph. These have the profiles
-- that they name, so that none of them is deleted.
CREATE TABLE project_profiles (
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    profile_id TEXT NOT NULL REFERENCES profiles (id),
    PRIMARY KEY (project_id, profile_id)
) STRICT;

CREATE INDEX project_profiles_profile ON project_profiles (profile_id);

-- Only of published versions: a draft can name what is not there.
CREATE TABLE workflow_profiles (
    workflow_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    profile_id TEXT NOT NULL REFERENCES profiles (id),
    PRIMARY KEY (workflow_id, version, profile_id),
    FOREIGN KEY (workflow_id, version)
        REFERENCES workflow_versions (workflow_id, version) ON DELETE CASCADE
) STRICT;

CREATE INDEX workflow_profiles_profile ON workflow_profiles (profile_id);

-- Whether the project takes only accounts that are limited to it.
ALTER TABLE projects ADD COLUMN own_accounts INTEGER NOT NULL DEFAULT 0;
