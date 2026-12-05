-- Snapshots of the records the store holds in memory: every record of a
-- kind at one sequence number of the log, compressed in parts that stay
-- far below SQLite's limit on a value, with the version of the kind's
-- schema that wrote it.
CREATE TABLE snapshots (
    sequence INTEGER NOT NULL,
    kind TEXT NOT NULL,
    part INTEGER NOT NULL CHECK(part >= 0),
    version INTEGER NOT NULL CHECK(version > 0),
    records BLOB NOT NULL CHECK(typeof(records) = 'blob'),
    PRIMARY KEY(sequence, kind, part)
);

-- The last entry of each class that retention removed, so a reader whose
-- cursor is older resyncs.
CREATE TABLE log_forgotten (
    class TEXT PRIMARY KEY CHECK(class IN ('state','journal','edit')),
    through INTEGER NOT NULL CHECK(through > 0)
);
