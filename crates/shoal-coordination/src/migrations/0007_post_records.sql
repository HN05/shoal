-- A post keeps in a record each value no constraint or index names: when
-- it was made, its text, the names of its sender and of the party a
-- forward passed the thread to, and the place of the alert that carried
-- it. Its sender and that alert keep columns, which queries across every
-- thread's posts find by an index.
PRAGMA legacy_alter_table=ON;

CREATE TABLE thread_posts_record (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    side TEXT CHECK(side IN ('opener','holder')),
    sender TEXT NOT NULL CHECK(sender IN ('user','space','shoal')),
    sender_id TEXT,
    in_chat INTEGER NOT NULL DEFAULT 0 CHECK(in_chat IN (0,1)),
    forwards INTEGER NOT NULL DEFAULT 0 CHECK(forwards IN (0,1)),
    alert_id INTEGER,
    ui TEXT CHECK (json_valid(ui)),
    answer TEXT CHECK (json_valid(answer)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO thread_posts_record(id,thread_id,side,sender,sender_id,in_chat,forwards,alert_id,
        ui,answer,record)
    SELECT id,thread_id,side,sender,sender_id,in_chat,forwards,alert_id,ui,answer,
        json_patch(json_object('created_at',created_at,'text',text),
            json_object('sender_name',sender_name,'sender_number',sender_number,
                'forwarded_to',forwarded_to,'forwarded_name',forwarded_name,
                'forwarded_number',forwarded_number,'alert_seq',alert_seq))
    FROM thread_posts;
-- The rebuilt table takes the old one's sequence, so it goes on numbering
-- where that stopped.
DELETE FROM sqlite_sequence WHERE name='thread_posts_record';
UPDATE sqlite_sequence SET name='thread_posts_record' WHERE name='thread_posts';
DROP TABLE thread_posts;
ALTER TABLE thread_posts_record RENAME TO thread_posts;
CREATE INDEX thread_posts_thread ON thread_posts(thread_id, id);
CREATE INDEX thread_posts_sender ON thread_posts(sender_id) WHERE sender_id IS NOT NULL;
CREATE INDEX thread_posts_alert ON thread_posts(alert_id) WHERE alert_id IS NOT NULL;

PRAGMA legacy_alter_table=OFF;
