-- The schema Shoal v0.27.4 wrote in crates/shoal-gate/src/migrations/schema.sql.

CREATE TABLE gate_subject_sessions (
    space_id TEXT NOT NULL,
    subject TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, subject),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE gate_action_verdicts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    action TEXT NOT NULL,
    verdict TEXT NOT NULL CHECK(verdict IN ('allow','deny','escalate','failed')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE INDEX gate_action_verdicts_action ON gate_action_verdicts(space_id, action);
