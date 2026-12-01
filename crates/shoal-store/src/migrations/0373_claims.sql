-- The claims operations that span I/O record before the I/O starts, so a
-- conflicting decision reads them in its own transaction. Each names the
-- daemon run that made it, whose successor releases it at startup.
CREATE TABLE claims (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    mode TEXT NOT NULL CHECK(mode IN ('shared', 'exclusive')),
    daemon_run TEXT NOT NULL
);

-- What a claim covers: its kind's subjects, such as spaces or issues, which
-- it takes all at once.
CREATE TABLE claim_subjects (
    claim INTEGER NOT NULL REFERENCES claims(id) ON DELETE CASCADE,
    subject TEXT NOT NULL,
    PRIMARY KEY (claim, subject)
);

CREATE INDEX claim_subjects_by_subject ON claim_subjects(subject);
