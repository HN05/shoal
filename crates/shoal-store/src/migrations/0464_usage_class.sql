-- The change log gains the usage class: one entry per model response, which
-- `shoal-usage` appends and the sweep packs like the journal.
CREATE TABLE dictionaries_usage (
    id INTEGER PRIMARY KEY,
    class TEXT NOT NULL CHECK(class IN ('state','journal','edit','usage')),
    content BLOB NOT NULL CHECK(length(content) > 0)
);
INSERT INTO dictionaries_usage(id,class,content) SELECT id,class,content FROM dictionaries;
DROP TABLE dictionaries;
ALTER TABLE dictionaries_usage RENAME TO dictionaries;

CREATE TABLE log_blocks_usage (
    id INTEGER PRIMARY KEY,
    space TEXT,
    class TEXT NOT NULL CHECK(class IN ('journal','edit','usage')),
    first_sequence INTEGER NOT NULL,
    last_sequence INTEGER NOT NULL CHECK(last_sequence >= first_sequence),
    first_at INTEGER NOT NULL,
    last_at INTEGER NOT NULL CHECK(last_at >= first_at),
    dictionary INTEGER NOT NULL REFERENCES dictionaries(id),
    body BLOB NOT NULL CHECK(length(body) > 0)
);
INSERT INTO log_blocks_usage(id,space,class,first_sequence,last_sequence,first_at,last_at,dictionary,body)
    SELECT id,space,class,first_sequence,last_sequence,first_at,last_at,dictionary,body FROM log_blocks;
DROP TABLE log_blocks;
ALTER TABLE log_blocks_usage RENAME TO log_blocks;
CREATE INDEX log_blocks_by_space ON log_blocks(space, last_sequence);
CREATE INDEX log_blocks_by_sequence ON log_blocks(last_sequence);

CREATE TABLE log_usage (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    class TEXT NOT NULL CHECK(class IN ('state','journal','edit','usage')),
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
INSERT INTO log_usage(sequence,at,class,kind,key,space,thread,dictionary,compressed,body)
    SELECT sequence,at,class,kind,key,space,thread,dictionary,compressed,body FROM log;

-- Sequence numbers keep increasing past those retention removed.
DELETE FROM sqlite_sequence WHERE name='log_usage';
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'log_usage', seq FROM sqlite_sequence WHERE name='log';

DROP TABLE log;
ALTER TABLE log_usage RENAME TO log;
CREATE INDEX log_by_space ON log(space, sequence);
CREATE INDEX log_by_age ON log(class, at);
CREATE INDEX log_by_class ON log(class, sequence);
CREATE INDEX log_by_kind ON log(kind, at);

CREATE TABLE log_forgotten_usage (
    class TEXT PRIMARY KEY CHECK(class IN ('state','journal','edit','usage')),
    through INTEGER NOT NULL CHECK(through > 0)
);
INSERT INTO log_forgotten_usage(class,through) SELECT class,through FROM log_forgotten;
DROP TABLE log_forgotten;
ALTER TABLE log_forgotten_usage RENAME TO log_forgotten;
