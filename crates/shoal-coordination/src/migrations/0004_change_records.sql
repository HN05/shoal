-- A change keeps in a record each value no constraint names: where and
-- when it was made, the file and versions it touched and its line counts.
PRAGMA legacy_alter_table=ON;

CREATE TABLE space_changes_record (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    number INTEGER NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    author TEXT NOT NULL CHECK(author IN ('agent','mixed','others')),
    kind TEXT NOT NULL CHECK(kind IN ('text','generated','binary','large')),
    thread_id INTEGER REFERENCES threads(id) ON DELETE CASCADE,
    start INTEGER,
    end INTEGER,
    latest_start INTEGER,
    latest_end INTEGER,
    state TEXT NOT NULL CHECK(state IN ('unchanged','changed','outdated')),
    removed TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(removed)),
    added TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(added)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    UNIQUE(space_id, number),
    CHECK((start IS NULL) = (end IS NULL)
        AND (latest_start IS NULL) = (latest_end IS NULL)
        AND (start IS NULL) = (latest_start IS NULL))
);
INSERT INTO space_changes_record(id,space_id,number,repository_id,author,kind,thread_id,start,
        end,latest_start,latest_end,state,removed,added,record)
    SELECT id,space_id,number,repository_id,author,kind,thread_id,start,end,latest_start,
        latest_end,state,removed,added,
        json_patch(json_object('space_name',space_name,'made_at',made_at,'path',path,
                'before',before_start,'added',added_count,'removed',removed_count,
                'latest_path',latest_path),
            json_object('turn',turn,'execution',execution_id,'commit',commit_id,'blob',blob,
                'size',size,'latest_blob',latest_blob))
    FROM space_changes;
-- The rebuilt table takes the old one's sequence, so it goes on numbering
-- where that stopped.
DELETE FROM sqlite_sequence WHERE name='space_changes_record';
UPDATE sqlite_sequence SET name='space_changes_record' WHERE name='space_changes';
DROP TABLE space_changes;
ALTER TABLE space_changes_record RENAME TO space_changes;
CREATE INDEX space_changes_thread ON space_changes(thread_id);
CREATE INDEX space_changes_repository ON space_changes(repository_id);

PRAGMA legacy_alter_table=OFF;
