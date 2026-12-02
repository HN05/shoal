-- A viewer's port joins its process in the row's record.
CREATE TABLE demo_viewers_record (
    execution_id TEXT PRIMARY KEY REFERENCES demos(execution_id) ON DELETE CASCADE,
    serving INTEGER NOT NULL CHECK(serving IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO demo_viewers_record(execution_id, serving, record)
    SELECT execution_id, serving, json_object('port', port, 'process', json(process))
    FROM demo_viewers;
DROP TABLE demo_viewers;
ALTER TABLE demo_viewers_record RENAME TO demo_viewers;
