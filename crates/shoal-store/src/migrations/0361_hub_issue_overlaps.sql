-- The pairs of spaces on different machines the hub found working one issue
-- and told of it, each pair once per issue, `first_id` before `second_id`.
CREATE TABLE hub_issue_overlaps (
    url TEXT NOT NULL,
    first_id TEXT NOT NULL,
    second_id TEXT NOT NULL,
    PRIMARY KEY(url, first_id, second_id)
);
