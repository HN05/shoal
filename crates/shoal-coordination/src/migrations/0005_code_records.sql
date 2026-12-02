-- A reference to code keeps in a record each value no constraint names:
-- the space it was made in, the file and versions it points at and its
-- snippet.
PRAGMA legacy_alter_table=ON;

CREATE TABLE thread_code_record (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    post_id INTEGER NOT NULL REFERENCES thread_posts(id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    start INTEGER,
    end INTEGER,
    latest_start INTEGER,
    latest_end INTEGER,
    state TEXT NOT NULL CHECK(state IN ('unchanged','changed','outdated')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK((start IS NULL) = (end IS NULL)
        AND (latest_start IS NULL) = (latest_end IS NULL)
        AND (start IS NULL) = (latest_start IS NULL))
);
INSERT INTO thread_code_record(id,post_id,space_id,repository_id,start,end,latest_start,
        latest_end,state,record)
    SELECT id,post_id,space_id,repository_id,start,end,latest_start,latest_end,state,
        json_patch(json_object('space_name',space_name,'path',path,'latest_path',latest_path),
            json_object('commit',commit_id,'blob',blob,'snippet',snippet,
                'latest_blob',latest_blob))
    FROM thread_code;
-- The rebuilt table takes the old one's sequence, so it goes on numbering
-- where that stopped.
DELETE FROM sqlite_sequence WHERE name='thread_code_record';
UPDATE sqlite_sequence SET name='thread_code_record' WHERE name='thread_code';
DROP TABLE thread_code;
ALTER TABLE thread_code_record RENAME TO thread_code;
CREATE INDEX thread_code_post ON thread_code(post_id);
CREATE INDEX thread_code_space ON thread_code(space_id);
CREATE INDEX thread_code_repository ON thread_code(repository_id);

PRAGMA legacy_alter_table=OFF;
