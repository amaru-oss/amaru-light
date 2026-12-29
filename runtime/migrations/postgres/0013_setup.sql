-- The end of the first setup. It has a row once someone finished or skipped it.
CREATE TABLE setup (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    outcome TEXT NOT NULL CHECK (outcome IN ('finished', 'skipped')),
    completed_at TIMESTAMPTZ NOT NULL
);
