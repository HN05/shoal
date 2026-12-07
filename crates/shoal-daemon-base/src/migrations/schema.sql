-- The schema the migrations of the daemon-base schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-daemon-base -E 'test(a_new_database_takes)'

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
