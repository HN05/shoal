-- A space's engagement, its reply times and its wake timer keep their
-- values in a record.
PRAGMA legacy_alter_table=ON;

CREATE TABLE space_engagement_record (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_engagement_record(space_id,record)
    SELECT space_id,json_patch('{}',json_object('interacted_at',interacted_at,
            'turn_ended_at',turn_ended_at,'previous_turn_ended_at',previous_turn_ended_at))
        FROM space_engagement;
DROP TABLE space_engagement;
ALTER TABLE space_engagement_record RENAME TO space_engagement;

CREATE TABLE reply_times_record (
    id INTEGER PRIMARY KEY,
    space_id TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO reply_times_record(id,space_id,record)
    SELECT id,space_id,json_object('seconds',seconds) FROM reply_times;
DROP TABLE reply_times;
ALTER TABLE reply_times_record RENAME TO reply_times;
CREATE INDEX reply_times_space ON reply_times(space_id, id);

CREATE TABLE space_wake_timers_record (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_wake_timers_record(space_id,record)
    SELECT space_id,json_patch('{}',json_object('due_at',due_at,'message',message))
        FROM space_wake_timers;
DROP TABLE space_wake_timers;
ALTER TABLE space_wake_timers_record RENAME TO space_wake_timers;

PRAGMA legacy_alter_table=OFF;
