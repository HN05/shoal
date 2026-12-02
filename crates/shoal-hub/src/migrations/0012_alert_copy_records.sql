-- The revision of a machine's alert that the hub's copy holds moves into
-- the copy's record.
CREATE TABLE hub_user_alerts_record (
    member_id TEXT NOT NULL,
    id INTEGER NOT NULL,
    alert TEXT NOT NULL CHECK (json_valid(alert)),
    read_marked INTEGER NOT NULL DEFAULT 0 CHECK(read_marked IN (0,1)),
    deleted INTEGER NOT NULL DEFAULT 0 CHECK(deleted IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(member_id, id)
);
INSERT INTO hub_user_alerts_record(member_id, id, alert, read_marked, deleted, record)
    SELECT member_id, id, alert, read_marked, deleted, json_object('seq', seq)
    FROM hub_user_alerts;
DROP TABLE hub_user_alerts;
ALTER TABLE hub_user_alerts_record RENAME TO hub_user_alerts;
