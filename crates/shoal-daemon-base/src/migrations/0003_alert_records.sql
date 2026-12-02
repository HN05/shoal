-- What an alert says and names moves into its record: its kind, the name
-- of the space it names, the key of the request it asks about, its text
-- and its files another machine keeps. Its time stays a column, which its
-- expiry finds it by through an index. The writer gives each new alert
-- its place, so the sequence keeps the last place in a record.
PRAGMA legacy_alter_table=ON;

DROP TRIGGER alert_places;

CREATE TABLE alerts_record (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    seq INTEGER,
    created_at INTEGER NOT NULL,
    sender TEXT NOT NULL CHECK(sender IN ('user','space','shoal')),
    recipient_id TEXT NOT NULL,
    space_id TEXT,
    wakes INTEGER NOT NULL DEFAULT 1 CHECK(wakes IN (0,1)),
    for_user INTEGER NOT NULL DEFAULT 0 CHECK(for_user IN (0,1)),
    read INTEGER NOT NULL DEFAULT 0 CHECK(read IN (0,1)),
    in_chat INTEGER NOT NULL DEFAULT 0 CHECK(in_chat IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK(sender <> 'space' OR space_id IS NOT NULL),
    FOREIGN KEY(recipient_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO alerts_record(id,seq,created_at,sender,recipient_id,space_id,wakes,for_user,read,
        in_chat,record)
    SELECT id,seq,created_at,sender,recipient_id,space_id,wakes,for_user,read,in_chat,
        json_object('kind',kind,'space',space,'subject',subject,'message',message,
            'relayed_files',json(relayed_files))
    FROM alerts;
-- The rebuilt table takes the old one's sequence, which numbers alerts
-- before a hub does.
DELETE FROM sqlite_sequence WHERE name='alerts_record';
UPDATE sqlite_sequence SET name='alerts_record' WHERE name='alerts';
DROP TABLE alerts;
ALTER TABLE alerts_record RENAME TO alerts;
CREATE INDEX alerts_unread ON alerts(recipient_id, read, id);
CREATE UNIQUE INDEX alerts_by_seq ON alerts(seq);
CREATE INDEX alerts_created ON alerts(recipient_id, created_at);

CREATE TABLE alert_sequence_record (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO alert_sequence_record(id,record)
    SELECT id, json_object('last', last) FROM alert_sequence;
DROP TABLE alert_sequence;
ALTER TABLE alert_sequence_record RENAME TO alert_sequence;

PRAGMA legacy_alter_table=OFF;
