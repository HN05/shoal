-- A CI job waits in the pool keyed by its repository's origin and the
-- forge's handle, so every machine's report of it names one row.
CREATE TABLE hub_pool_jobs (
    space_id TEXT PRIMARY KEY REFERENCES hub_pool(space_id) ON DELETE CASCADE,
    origin TEXT NOT NULL,
    handle TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    UNIQUE(origin, handle)
);

-- The jobs the pool removed lately, so a report polled before their
-- removal cannot add them back.
CREATE TABLE hub_pool_gone_jobs (
    origin TEXT NOT NULL,
    handle TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(origin, handle)
);
