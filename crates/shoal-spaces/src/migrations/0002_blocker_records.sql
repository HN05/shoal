-- Each blocker's values move into a record, beside the step columns that
-- a CHECK names.
CREATE TABLE space_blockers_new (
    space_id TEXT NOT NULL REFERENCES space_progress(space_id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    step_key TEXT,
    step_name TEXT CHECK(step_key IS NULL OR step_name IS NULL),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, position)
);

INSERT INTO space_blockers_new(space_id,position,step_key,step_name,record)
SELECT space_id,position,step_key,step_name,
    CASE WHEN lookup_failed IS NULL
        THEN json_object('kind',kind,'target',target,'name',name,'reason',reason)
        ELSE json_object('kind',kind,'target',target,'name',name,'reason',reason,
            'lookup_failed',lookup_failed)
    END
FROM space_blockers;

DROP TABLE space_blockers;

ALTER TABLE space_blockers_new RENAME TO space_blockers;
