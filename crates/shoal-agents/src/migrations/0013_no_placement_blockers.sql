-- A start that waits in the hub's pool has no record on the caller's
-- machine, so no launch waits for a claim behind a placement blocker. The
-- launches that did go on here, as a start whose pooling never reached the
-- hub does.
CREATE TABLE agent_queue_blockers_kinds (
    entry_id TEXT NOT NULL REFERENCES agent_queue(id) ON DELETE CASCADE,
    kind TEXT NOT NULL
        CHECK(kind IN ('space','launch','issue','pr','ci_run','setup')),
    target TEXT NOT NULL,
    PRIMARY KEY(entry_id, kind, target)
);
INSERT INTO agent_queue_blockers_kinds(entry_id, kind, target)
    SELECT entry_id, kind, target FROM agent_queue_blockers WHERE kind != 'placement';
DROP TABLE agent_queue_blockers;
ALTER TABLE agent_queue_blockers_kinds RENAME TO agent_queue_blockers;
CREATE INDEX agent_queue_blocker_targets ON agent_queue_blockers(kind, target);
