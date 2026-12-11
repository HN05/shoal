-- Spaces move into the store's records, so the gate's sessions and verdicts
-- refer to their space's record instead of its row, as the gate schema's
-- table references declare. The rebuilds run with foreign keys off.
PRAGMA legacy_alter_table=ON;

CREATE TABLE gate_subject_sessions_rebuilt (
    space_id TEXT NOT NULL,
    subject TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, subject)
);
INSERT INTO gate_subject_sessions_rebuilt(space_id,subject,record)
    SELECT space_id,subject,record FROM "gate_subject_sessions";
DROP TABLE "gate_subject_sessions";
ALTER TABLE gate_subject_sessions_rebuilt RENAME TO "gate_subject_sessions";

CREATE TABLE gate_action_verdicts_rebuilt (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    action TEXT NOT NULL,
    verdict TEXT NOT NULL CHECK(verdict IN ('allow','deny','escalate','failed')),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO gate_action_verdicts_rebuilt(id,space_id,action,verdict,record)
    SELECT id,space_id,action,verdict,record FROM "gate_action_verdicts";
DROP TABLE "gate_action_verdicts";
ALTER TABLE gate_action_verdicts_rebuilt RENAME TO "gate_action_verdicts";
CREATE INDEX gate_action_verdicts_action ON gate_action_verdicts(space_id, action);
-- The rebuild leaves a sequence of 0 for a table with no verdicts yet,
-- which means what none does; a new database records none.
DELETE FROM sqlite_sequence WHERE name='gate_action_verdicts' AND seq=0;

PRAGMA legacy_alter_table=OFF;
