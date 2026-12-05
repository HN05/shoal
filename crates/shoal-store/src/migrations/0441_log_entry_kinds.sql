-- A history entry may name its kind, as a journal event names its event's
-- kind, so that readers and retention select entries by kind without
-- decoding bodies. A key still marks a state entry alone.
CREATE TABLE log_kinds (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    class TEXT NOT NULL CHECK(class IN ('state','journal','edit')),
    kind TEXT,
    key TEXT,
    space TEXT,
    thread INTEGER CHECK(thread IS NULL OR space IS NOT NULL),
    dictionary INTEGER REFERENCES dictionaries(id),
    compressed INTEGER NOT NULL CHECK(compressed IN (0,1)),
    body BLOB,
    CHECK((class = 'state') = (key IS NOT NULL)),
    CHECK(kind IS NOT NULL OR class <> 'state'),
    CHECK(body IS NOT NULL OR class = 'state'),
    CHECK(dictionary IS NULL OR compressed = 1)
);

INSERT INTO log_kinds(sequence,at,class,kind,key,space,thread,dictionary,compressed,body)
    SELECT sequence,at,class,kind,key,space,thread,dictionary,compressed,body FROM log;

-- Sequence numbers keep increasing past those retention removed.
DELETE FROM sqlite_sequence WHERE name='log_kinds';
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'log_kinds', seq FROM sqlite_sequence WHERE name='log';

DROP TABLE log;
ALTER TABLE log_kinds RENAME TO log;

CREATE INDEX log_by_space ON log(space, sequence);
CREATE INDEX log_by_age ON log(class, at);
CREATE INDEX log_by_class ON log(class, sequence);
CREATE INDEX log_by_kind ON log(kind, at);

-- The kinds of the entries each block holds, with how many of each, so a
-- read by kind decompresses only the blocks that hold one.
CREATE TABLE log_block_kinds (
    block INTEGER NOT NULL REFERENCES log_blocks(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    entries INTEGER NOT NULL CHECK(entries > 0),
    PRIMARY KEY(block, kind)
) WITHOUT ROWID;
CREATE INDEX log_block_kinds_by_kind ON log_block_kinds(kind, block);
