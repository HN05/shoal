-- The schema Shoal v0.27.4 wrote in crates/shoal-daemon-base/src/migrations/schema.sql.

CREATE TABLE claim_subjects (
    claim INTEGER NOT NULL REFERENCES claims(id) ON DELETE CASCADE,
    subject TEXT NOT NULL,
    PRIMARY KEY (claim, subject)
);

CREATE TABLE claim_states (
    id INTEGER PRIMARY KEY REFERENCES claims(id) ON DELETE CASCADE,
    mode TEXT NOT NULL CHECK(mode IN ('shared', 'exclusive')),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE INDEX claim_subjects_by_subject ON claim_subjects(subject);
