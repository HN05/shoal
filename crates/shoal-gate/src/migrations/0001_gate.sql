-- The gate's sessions and verdicts, which the reviews' schema kept until its
-- migration 7 dropped them, so the daemon migrates this schema after that
-- one. A gate session starts anew and a denial counts from here.
CREATE TABLE gate_sessions (
    space_id TEXT NOT NULL,
    subject TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, subject),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE gate_verdicts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    action TEXT NOT NULL,
    verdict TEXT NOT NULL CHECK(verdict IN ('allow','deny','escalate','failed')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX gate_verdicts_action ON gate_verdicts(space_id, action);
