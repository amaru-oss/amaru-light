-- What the agents know and can be told to use.
CREATE TABLE resources (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    version BIGINT NOT NULL,
    revision BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL
);

CREATE TABLE resource_versions (
    resource_id TEXT NOT NULL REFERENCES resources (id) ON DELETE CASCADE,
    version BIGINT NOT NULL,
    content TEXT NOT NULL,
    source TEXT,
    note TEXT,
    digest TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (resource_id, version)
);

-- What the operator wrote about a role is JSON.
CREATE TABLE roles (
    id TEXT PRIMARY KEY,
    builtin BOOLEAN NOT NULL,
    revision BIGINT NOT NULL,
    role TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL
);

-- The resources that the JSON of a role names, so that none of them is deleted.
CREATE TABLE role_resources (
    role_id TEXT NOT NULL REFERENCES roles (id) ON DELETE CASCADE,
    resource_id TEXT NOT NULL REFERENCES resources (id),
    PRIMARY KEY (role_id, resource_id)
);

CREATE INDEX role_resources_resource ON role_resources (resource_id);

-- The roles to start with. Their operator can change them.
INSERT INTO roles (id, builtin, revision, role, created_at, updated_at) VALUES
    ('0000000000000000000000000001', TRUE, 1, '{"name": "Software Architect", "description": "Shapes the structure of the system and the decisions behind it."}', now(), now()),
    ('0000000000000000000000000002', TRUE, 1, '{"name": "Senior Software Engineer", "description": "Implements issues end to end, with tests, and owns the pull request."}', now(), now()),
    ('0000000000000000000000000003', TRUE, 1, '{"name": "Code Reviewer", "description": "Reviews changes for correctness, clarity and risk."}', now(), now()),
    ('0000000000000000000000000004', TRUE, 1, '{"name": "QA Engineer", "description": "Designs and runs the tests that show a change works."}', now(), now()),
    ('0000000000000000000000000005', TRUE, 1, '{"name": "Security Engineer", "description": "Finds and fixes security weaknesses in the code and its dependencies."}', now(), now()),
    ('0000000000000000000000000006', TRUE, 1, '{"name": "Technical Writer", "description": "Writes and reviews the documentation that ships with the code."}', now(), now()),
    ('0000000000000000000000000007', TRUE, 1, '{"name": "DevOps Engineer", "description": "Builds and maintains the pipelines, builds and infrastructure code."}', now(), now()),
    ('0000000000000000000000000008', TRUE, 1, '{"name": "Triage", "description": "Judges how much effort a ticket or a change needs, and why, without doing the work."}', now(), now());
