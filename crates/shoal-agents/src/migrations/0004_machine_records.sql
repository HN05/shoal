-- The machine's pause and caffeine keep their times in a record.
PRAGMA legacy_alter_table=ON;

CREATE TABLE machine_pause_record (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO machine_pause_record(id,record)
    SELECT id,json_object('paused_at',paused_at) FROM machine_pause;
DROP TABLE machine_pause;
ALTER TABLE machine_pause_record RENAME TO machine_pause;

CREATE TABLE machine_caffeine_record (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    level TEXT NOT NULL CHECK(level IN ('off','handover','finish','on')),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO machine_caffeine_record(id,level,record)
    SELECT id,level,iif(until IS NULL,json_object('since',since),
            json_object('since',since,'until',until))
        FROM machine_caffeine;
DROP TABLE machine_caffeine;
ALTER TABLE machine_caffeine_record RENAME TO machine_caffeine;

PRAGMA legacy_alter_table=OFF;
