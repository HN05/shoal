-- The pairs of spaces on different machines the hub found working one issue,
-- each pair once per issue, `first_id` before `second_id`: `told` once every
-- alert of it went, else pending since the delivery `attempted_at` began,
-- which claimed it as `attempt`.
CREATE TABLE hub_issue_overlaps (
    url TEXT NOT NULL,
    first_id TEXT NOT NULL,
    second_id TEXT NOT NULL,
    told INTEGER NOT NULL DEFAULT 0 CHECK(told IN (0,1)),
    attempted_at INTEGER NOT NULL,
    attempt INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(url, first_id, second_id)
);

-- Each recipient a pair's alert reached, so a retried pair alerts only
-- those it has not.
CREATE TABLE hub_issue_overlap_deliveries (
    url TEXT NOT NULL,
    first_id TEXT NOT NULL,
    second_id TEXT NOT NULL,
    recipient TEXT NOT NULL,
    PRIMARY KEY(url, first_id, second_id, recipient)
);
