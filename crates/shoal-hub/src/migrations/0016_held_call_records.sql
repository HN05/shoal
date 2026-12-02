-- Who sent a call the hub holds, what it is, and when the hub took it move
-- into the call's record, which leaves out a space for a machine's own.
CREATE TABLE hub_queue_record (
    seq INTEGER PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    call TEXT NOT NULL CHECK (json_valid(call)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    expires_at INTEGER NOT NULL,
    delivering INTEGER NOT NULL DEFAULT 0 CHECK(delivering IN (0, 1))
);
INSERT INTO hub_queue_record(seq, member_id, call, record, expires_at, delivering)
    SELECT seq, member_id, call,
        json_patch('{}', json_object('sender', sender_id, 'sender_space', sender_space,
            'summary', summary, 'queued_at', queued_at)),
        expires_at, delivering
    FROM hub_queue;
DROP TABLE hub_queue;
ALTER TABLE hub_queue_record RENAME TO hub_queue;
CREATE INDEX hub_queue_member ON hub_queue(member_id, seq);
CREATE INDEX hub_queue_expiry ON hub_queue(expires_at);
