-- A gate session's agent, session, last commit and time join its rules in
-- one record, and a verdict's reason and time move into a record beside
-- its action and verdict.
CREATE TABLE gate_sessions_record (
    space_id TEXT NOT NULL,
    subject TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, subject),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO gate_sessions_record(space_id, subject, record)
    SELECT space_id, subject,
        json_object('agent', agent, 'rules', json(rules), 'session', session, 'seen', seen,
            'updated_at', updated_at)
    FROM gate_sessions;
DROP TABLE gate_sessions;
ALTER TABLE gate_sessions_record RENAME TO gate_sessions;

CREATE TABLE gate_verdicts_record (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    action TEXT NOT NULL,
    verdict TEXT NOT NULL CHECK(verdict IN ('allow','deny','escalate','failed')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO gate_verdicts_record(id, space_id, action, verdict, record)
    SELECT id, space_id, action, verdict,
        json_object('reason', reason, 'created_at', created_at)
    FROM gate_verdicts;
-- The new table goes on numbering where the old one stopped.
DELETE FROM sqlite_sequence WHERE name='gate_verdicts_record';
INSERT INTO sqlite_sequence(name, seq)
    SELECT 'gate_verdicts_record', seq FROM sqlite_sequence WHERE name='gate_verdicts';
DROP TABLE gate_verdicts;
ALTER TABLE gate_verdicts_record RENAME TO gate_verdicts;
CREATE INDEX gate_verdicts_action ON gate_verdicts(space_id, action);
