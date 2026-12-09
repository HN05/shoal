-- Repositories move into the store's records, so the tables that named one
-- by a foreign key refer to its record instead, as the schema's table
-- references declare. The rebuilds run with foreign keys off, so dropping an
-- old table cascades to none of the rows that reference it.
PRAGMA legacy_alter_table=ON;

CREATE TABLE failed_launches_rebuilt (
    id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL UNIQUE REFERENCES spaces(id) ON DELETE CASCADE,
    repository_id TEXT,
    issue_labels TEXT CHECK (json_valid(issue_labels)),
    plan TEXT NOT NULL CHECK (json_valid(plan)),
    env TEXT NOT NULL CHECK (json_valid(env)),
    narrowing TEXT CHECK (json_valid(narrowing)),
    priority INTEGER CHECK(priority BETWEEN 0 AND 100),
    source TEXT CHECK (json_valid(source)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO failed_launches_rebuilt(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record)
    SELECT id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record FROM "failed_launches";
DROP TABLE "failed_launches";
ALTER TABLE failed_launches_rebuilt RENAME TO "failed_launches";

PRAGMA legacy_alter_table=OFF;
