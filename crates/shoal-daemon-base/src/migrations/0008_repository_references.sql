-- Repositories move into the store's records, so the tables that named one
-- by a foreign key refer to its record instead, as the schema's table
-- references declare. The rebuilds run with foreign keys off, so dropping an
-- old table cascades to none of the rows that reference it.
PRAGMA legacy_alter_table=ON;

CREATE TABLE run_usage_rebuilt (
    repository_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('ci_job','command','seed_build')),
    key TEXT NOT NULL CHECK (json_valid(key)),
    family TEXT CHECK (json_valid(family)),
    ended_at INTEGER NOT NULL,
    whole INTEGER NOT NULL CHECK(whole IN (0,1)),
    oom_killed INTEGER NOT NULL CHECK(oom_killed IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO run_usage_rebuilt(repository_id,kind,key,family,ended_at,whole,oom_killed,record)
    SELECT repository_id,kind,key,family,ended_at,whole,oom_killed,record FROM "run_usage";
DROP TABLE "run_usage";
ALTER TABLE run_usage_rebuilt RENAME TO "run_usage";
CREATE INDEX run_usage_runs ON run_usage(repository_id, kind, key, ended_at);
CREATE INDEX run_usage_families ON run_usage(repository_id, family, ended_at);

PRAGMA legacy_alter_table=OFF;
