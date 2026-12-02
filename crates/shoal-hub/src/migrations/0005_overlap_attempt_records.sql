-- A pending pair's attempt, and when its delivery began, move into the
-- pair's record.
CREATE TABLE hub_issue_overlaps_record (
    url TEXT NOT NULL,
    first_id TEXT NOT NULL,
    second_id TEXT NOT NULL,
    told INTEGER NOT NULL DEFAULT 0 CHECK(told IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(url, first_id, second_id)
);
INSERT INTO hub_issue_overlaps_record(url, first_id, second_id, told, record)
    SELECT url, first_id, second_id, told,
        json_object('attempt', attempt, 'attempted_at', attempted_at)
    FROM hub_issue_overlaps;
DROP TABLE hub_issue_overlaps;
ALTER TABLE hub_issue_overlaps_record RENAME TO hub_issue_overlaps;
