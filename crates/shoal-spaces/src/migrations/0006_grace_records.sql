-- When a grace period ends moves into its record, beside the space and
-- the claim that a CHECK names.
CREATE TABLE cleanup_grace_new (
    space_id TEXT PRIMARY KEY,
    claimed INTEGER NOT NULL CHECK(claimed IN (0, 1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

INSERT INTO cleanup_grace_new(space_id,claimed,record)
SELECT space_id,claimed,json_object('cleanup_at',cleanup_at)
FROM cleanup_grace;

DROP TABLE cleanup_grace;

ALTER TABLE cleanup_grace_new RENAME TO cleanup_grace;
