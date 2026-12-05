-- Each repository takes a number that selects it, the existing ones in the
-- order they were registered, which their rows keep. The rebuild keeps the
-- references of other tables naming repositories, and runs with foreign
-- keys off, so dropping the old table cascades to none of them.
PRAGMA legacy_alter_table=ON;

CREATE TABLE repositories_numbered (
    id TEXT PRIMARY KEY,
    number INTEGER NOT NULL UNIQUE,
    path TEXT NOT NULL UNIQUE,
    name TEXT,
    contribution INTEGER NOT NULL DEFAULT 0 CHECK(contribution IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO repositories_numbered(id,number,path,name,contribution,record)
    SELECT id,ROW_NUMBER() OVER (ORDER BY rowid),path,name,contribution,record
    FROM repositories;
DROP TABLE repositories;
ALTER TABLE repositories_numbered RENAME TO repositories;
CREATE UNIQUE INDEX repository_names ON repositories(name) WHERE name IS NOT NULL;

PRAGMA legacy_alter_table=OFF;
