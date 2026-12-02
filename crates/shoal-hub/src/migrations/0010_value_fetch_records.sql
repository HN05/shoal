-- When a machine first and last fetched a setting from another's command
-- moves into the row's record.
CREATE TABLE hub_value_fetches_record (
    requester TEXT NOT NULL REFERENCES hub_members(id),
    machine TEXT NOT NULL REFERENCES hub_members(id),
    setting TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(requester, machine, setting)
);
INSERT INTO hub_value_fetches_record(requester, machine, setting, record)
    SELECT requester, machine, setting,
        json_object('first_at', first_at, 'last_at', last_at)
    FROM hub_value_fetches;
DROP TABLE hub_value_fetches;
ALTER TABLE hub_value_fetches_record RENAME TO hub_value_fetches;
