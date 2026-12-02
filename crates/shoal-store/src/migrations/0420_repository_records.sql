-- What a repository was registered from, how recently it was used, where
-- its workspaces go and the URL it is shared under move into its record,
-- beside the columns a key, a CHECK or an index names. The rebuild keeps
-- the references of other tables naming repositories.
PRAGMA legacy_alter_table=ON;

CREATE TABLE repositories_record (
    id TEXT PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    name TEXT,
    contribution INTEGER NOT NULL DEFAULT 0 CHECK(contribution IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO repositories_record(id,path,name,contribution,record)
    SELECT id,path,name,contribution,
        json_object('source',source,'last_used',last_used,'workspaces_dir',workspaces_dir,
            'shared_url',shared_url)
    FROM repositories;
DROP TABLE repositories;
ALTER TABLE repositories_record RENAME TO repositories;
CREATE UNIQUE INDEX repository_names ON repositories(name) WHERE name IS NOT NULL;

PRAGMA legacy_alter_table=OFF;
