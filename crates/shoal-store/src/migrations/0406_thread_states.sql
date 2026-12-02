-- A thread keeps in core only its number, which other schemas read. The
-- rest of its row becomes thread_states, which the coordination schema
-- takes over. The rename leaves the references of other tables naming
-- threads, which keeps the IDs.
PRAGMA legacy_alter_table=ON;

ALTER TABLE threads RENAME TO thread_states;
DROP INDEX threads_number;
CREATE TABLE threads (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_number INTEGER,
    number INTEGER NOT NULL
);
INSERT INTO threads(id,space_number,number) SELECT id,space_number,number FROM thread_states;
-- The narrow table takes the old one's sequence, so it goes on numbering
-- where that stopped.
DELETE FROM sqlite_sequence WHERE name='threads';
UPDATE sqlite_sequence SET name='threads' WHERE name='thread_states';
CREATE UNIQUE INDEX threads_number ON threads(space_number, number);

PRAGMA legacy_alter_table=OFF;
