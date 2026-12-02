-- Since when a dark machine's space had changes its package lacks moves
-- into the row's record, which leaves it out where it is unknown.
CREATE TABLE hub_dark_lags_record (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO hub_dark_lags_record(space_id, member_id, record)
    SELECT space_id, member_id, json_patch('{}', json_object('since', since))
    FROM hub_dark_lags;
DROP TABLE hub_dark_lags;
ALTER TABLE hub_dark_lags_record RENAME TO hub_dark_lags;
CREATE INDEX hub_dark_lags_member ON hub_dark_lags(member_id);
