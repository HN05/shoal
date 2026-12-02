-- What a merge's lookup and an assigned PR's title keep beside their keys
-- and lifecycles moves into each row's record, with the runs the lookup
-- found.
CREATE TABLE merge_runs_record (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    pr_url TEXT,
    remote_url TEXT CHECK((pr_url IS NULL) <> (remote_url IS NULL)),
    merge_commit TEXT NOT NULL,
    looking INTEGER NOT NULL DEFAULT 1 CHECK(looking IN (0,1)),
    ended INTEGER NOT NULL DEFAULT 0 CHECK(ended IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,merge_commit)
);
INSERT INTO merge_runs_record(space_id, pr_url, remote_url, merge_commit, looking, ended, record)
    SELECT space_id, pr_url, remote_url, merge_commit, looking, ended,
        json_object('branch', branch, 'merged_at', merged_at, 'runs', json(runs))
    FROM merge_runs;
DROP TABLE merge_runs;
ALTER TABLE merge_runs_record RENAME TO merge_runs;

CREATE TABLE space_pr_titles_record (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_pr_titles_record(space_id, url, record)
    SELECT space_id, url, json_object('title', title) FROM space_pr_titles;
DROP TABLE space_pr_titles;
ALTER TABLE space_pr_titles_record RENAME TO space_pr_titles;
