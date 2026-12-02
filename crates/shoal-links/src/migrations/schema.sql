-- The schema the migrations of the links schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-links -E 'test(a_new_database_takes)'

CREATE TABLE issue_assignments (
    url TEXT NOT NULL,
    login TEXT NOT NULL COLLATE NOCASE,
    PRIMARY KEY(url, login)
);

CREATE TABLE agent_assigned_issues (url TEXT PRIMARY KEY);

CREATE TABLE "pr_cleanup" (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "pr_activity" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)), state TEXT,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_item_activity" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)), state TEXT,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "pending_updates" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    updates TEXT NOT NULL CHECK (json_valid(updates)),
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "merge_runs" (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    pr_url TEXT,
    remote_url TEXT CHECK((pr_url IS NULL) <> (remote_url IS NULL)),
    merge_commit TEXT NOT NULL,
    looking INTEGER NOT NULL DEFAULT 1 CHECK(looking IN (0,1)),
    ended INTEGER NOT NULL DEFAULT 0 CHECK(ended IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,merge_commit)
);

CREATE TABLE "space_pr_titles" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_issue_details" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id,url) REFERENCES space_issue(space_id,url) ON DELETE CASCADE
);

CREATE TABLE "space_item_details" (
    space_id TEXT NOT NULL,
    relation TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,relation,url),
    FOREIGN KEY(space_id,relation,url) REFERENCES space_items(space_id,relation,url)
        ON DELETE CASCADE
);
