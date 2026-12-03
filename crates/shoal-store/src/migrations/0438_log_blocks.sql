-- The change log's history older than its resume window, packed into
-- blocks: one per space, class and day, its entries as one zstd frame
-- against the class's dictionary. A block holds each entry's sequence
-- number and header, so reads select blocks by their ranges.
CREATE TABLE log_blocks (
    id INTEGER PRIMARY KEY,
    space TEXT,
    class TEXT NOT NULL CHECK(class IN ('journal','edit')),
    first_sequence INTEGER NOT NULL,
    last_sequence INTEGER NOT NULL CHECK(last_sequence >= first_sequence),
    first_at INTEGER NOT NULL,
    last_at INTEGER NOT NULL CHECK(last_at >= first_at),
    dictionary INTEGER NOT NULL REFERENCES dictionaries(id),
    body BLOB NOT NULL CHECK(length(body) > 0)
);
CREATE INDEX log_blocks_by_space ON log_blocks(space, last_sequence);
CREATE INDEX log_blocks_by_sequence ON log_blocks(last_sequence);
