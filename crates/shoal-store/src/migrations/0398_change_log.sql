-- The dictionaries the log's bodies are compressed against, one class
-- each, kept while an entry names one.
CREATE TABLE dictionaries (
    id INTEGER PRIMARY KEY,
    class TEXT NOT NULL CHECK(class IN ('state','journal','edit')),
    content BLOB NOT NULL CHECK(length(content) > 0)
);

-- The append-only change log, one row per entry, in one sequence. A state
-- entry names its record's kind and key; its body is the record's whole
-- new value, and a remove has none. A history entry, a journal event or an
-- agent's edit, changes no live state.
CREATE TABLE log (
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
    CHECK((class = 'state') = (kind IS NOT NULL AND key IS NOT NULL)),
    CHECK(body IS NOT NULL OR class = 'state'),
    CHECK(dictionary IS NULL OR compressed = 1)
);
CREATE INDEX log_by_space ON log(space, sequence);
CREATE INDEX log_by_age ON log(class, at);
