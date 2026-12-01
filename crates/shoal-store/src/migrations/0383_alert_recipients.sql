-- Every alert has a recipient: an alert to the user goes to space 0, which
-- stands for them. The rebuild keeps each alert's place, which the trigger
-- that numbers new alerts would change, so it comes back after the copy.
PRAGMA legacy_alter_table=ON;

CREATE TABLE alerts_recipient (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    created_at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    sender TEXT NOT NULL CHECK(sender IN ('user','space','shoal')),
    recipient_id TEXT NOT NULL,
    space TEXT,
    space_id TEXT,
    subject TEXT,
    message TEXT NOT NULL,
    wakes INTEGER NOT NULL DEFAULT 1 CHECK(wakes IN (0,1)),
    for_user INTEGER NOT NULL DEFAULT 0 CHECK(for_user IN (0,1)),
    read INTEGER NOT NULL DEFAULT 0 CHECK(read IN (0,1)),
    in_chat INTEGER NOT NULL DEFAULT 0 CHECK(in_chat IN (0,1)),
    relayed_files TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(relayed_files)),
    seq INTEGER,
    CHECK(sender <> 'space' OR space_id IS NOT NULL),
    FOREIGN KEY(recipient_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO alerts_recipient(id,created_at,kind,sender,recipient_id,space,space_id,subject,
        message,wakes,for_user,read,in_chat,relayed_files,seq)
    SELECT id,created_at,kind,sender,
            COALESCE(recipient_id,'00000000-0000-0000-0000-000000000000'),space,space_id,
            subject,message,wakes,for_user,read,in_chat,relayed_files,seq
        FROM alerts;
DELETE FROM sqlite_sequence WHERE name='alerts_recipient';
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'alerts_recipient', seq FROM sqlite_sequence WHERE name='alerts';
DROP TABLE alerts;
ALTER TABLE alerts_recipient RENAME TO alerts;
CREATE INDEX alerts_unread ON alerts(recipient_id, read, id);
CREATE UNIQUE INDEX alerts_by_seq ON alerts(seq);
CREATE TRIGGER alert_places AFTER INSERT ON alerts BEGIN
    UPDATE alert_sequence SET last=last+1;
    UPDATE alerts SET seq=(SELECT last FROM alert_sequence) WHERE id=NEW.id;
END;

PRAGMA legacy_alter_table=OFF;
