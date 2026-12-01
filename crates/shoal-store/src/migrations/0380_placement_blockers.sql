-- A launch can wait for a machine's claim of its pooled start.
CREATE TABLE agent_queue_blockers_marked (
    entry_id TEXT NOT NULL REFERENCES agent_queue(id) ON DELETE CASCADE,
    kind TEXT NOT NULL
        CHECK(kind IN ('space','launch','issue','pr','ci_run','setup','placement')),
    target TEXT NOT NULL,
    PRIMARY KEY(entry_id, kind, target)
);
INSERT INTO agent_queue_blockers_marked(entry_id, kind, target)
    SELECT entry_id, kind, target FROM agent_queue_blockers;
DROP TABLE agent_queue_blockers;
ALTER TABLE agent_queue_blockers_marked RENAME TO agent_queue_blockers;
CREATE INDEX agent_queue_blocker_targets ON agent_queue_blockers(kind, target);
