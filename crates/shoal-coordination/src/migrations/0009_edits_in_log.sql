-- Agents' edits move into the change log, which its step fills: each tool
-- call's edits are one edit entry, which an index row here finds by its
-- space, edit numbers and thread, and whose file versions its record
-- names. What changed about an edit since is its state record. A post
-- points at an edit by its entry and number.
CREATE TABLE edit_entries (
    sequence INTEGER PRIMARY KEY,
    space_id TEXT NOT NULL,
    repository_id TEXT NOT NULL,
    first INTEGER NOT NULL,
    last INTEGER NOT NULL,
    thread_id INTEGER REFERENCES threads(id) ON DELETE SET NULL,
    made_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK(first <= last)
);
CREATE UNIQUE INDEX edit_entries_numbers ON edit_entries(space_id, first);
CREATE INDEX edit_entries_thread ON edit_entries(thread_id) WHERE thread_id IS NOT NULL;
CREATE INDEX edit_entries_age ON edit_entries(repository_id, made_at);

CREATE TABLE edit_states (
    space_id TEXT NOT NULL,
    number INTEGER NOT NULL,
    thread_id INTEGER REFERENCES threads(id) ON DELETE SET NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, number)
);
CREATE INDEX edit_states_thread ON edit_states(thread_id) WHERE thread_id IS NOT NULL;

CREATE TABLE thread_post_edits (
    post_id INTEGER NOT NULL REFERENCES thread_posts(id) ON DELETE CASCADE,
    sequence INTEGER NOT NULL REFERENCES edit_entries(sequence),
    number INTEGER NOT NULL,
    PRIMARY KEY(post_id, sequence, number)
);
CREATE INDEX thread_post_edits_entry ON thread_post_edits(sequence);
