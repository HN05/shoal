-- What a local merge recorded moves into its record, beside its
-- repository and the method a CHECK names. No query finds a merge by its
-- branch, so its index goes.
CREATE TABLE merges_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    method TEXT NOT NULL CHECK(method IN ('merge','rebase','squash')),
    record TEXT NOT NULL CHECK (json_valid(record))
);

INSERT INTO merges_new(id,repository_id,method,record)
SELECT id,repository_id,method,
    json_object('default_branch',default_branch,'workspace_id',workspace_id,
        'workspace',workspace,'branch',branch,'source_commit',source_commit,
        'previous_commit',previous_commit,'result_commit',result_commit,
        'merged_at',merged_at)
FROM merges;

-- Carry the sequence over, so an ID never names a second merge. Copying
-- rows gives even an empty table an entry, which a new database lacks.
DELETE FROM sqlite_sequence WHERE name='merges_new';
INSERT INTO sqlite_sequence(name,seq) SELECT 'merges_new',seq FROM sqlite_sequence
    WHERE name='merges';

DROP TABLE merges;

ALTER TABLE merges_new RENAME TO merges;
