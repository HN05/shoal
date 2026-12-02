-- A claim keeps in core only its ID, which operations and claim subjects
-- reference. Its mode, kind and daemon run move to the daemon-base
-- schema's claim_states, keyed on the core row, the kind and run in its
-- record.
PRAGMA legacy_alter_table=ON;

CREATE TABLE claim_states (
    id INTEGER PRIMARY KEY REFERENCES claims(id) ON DELETE CASCADE,
    mode TEXT NOT NULL CHECK(mode IN ('shared', 'exclusive')),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO claim_states(id,mode,record)
    SELECT id,mode,json_object('kind',kind,'daemon_run',daemon_run) FROM claims;

CREATE TABLE claims_narrow (id INTEGER PRIMARY KEY AUTOINCREMENT);
INSERT INTO claims_narrow(id) SELECT id FROM claims;
-- The narrow table takes the old one's sequence, so it goes on numbering
-- where that stopped.
DELETE FROM sqlite_sequence WHERE name='claims_narrow';
UPDATE sqlite_sequence SET name='claims_narrow' WHERE name='claims';
DROP TABLE claims;
ALTER TABLE claims_narrow RENAME TO claims;

PRAGMA legacy_alter_table=OFF;
