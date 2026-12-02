-- What the hub keeps of a member beside the columns SQL keys or checks
-- moves into the member's record. Merging the fields into `{}` leaves out
-- those without a value. Other tables reference the members, so this
-- rebuild runs with foreign keys off.
CREATE TABLE hub_members_record (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK(kind IN ('machine','device')),
    public_key TEXT NOT NULL UNIQUE,
    number INTEGER,
    battery INTEGER CHECK(battery IN (0,1)),
    availability TEXT NOT NULL DEFAULT 'auto'
        CHECK(availability IN ('auto','always_on','intermittent')),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO hub_members_record(id, kind, public_key, number, battery, availability, record)
    SELECT id, kind, public_key, number, battery, availability,
        json_patch('{}', json_object('name', name, 'joined_at', joined_at,
            'version', version, 'last_seen', last_seen, 'revoked_at', revoked_at,
            'present_since', present_since, 'drop_alerted', drop_alerted,
            'dark_at', dark_at, 'takeover_after_minutes', takeover_after_minutes))
    FROM hub_members;
DROP TABLE hub_members;
ALTER TABLE hub_members_record RENAME TO hub_members;
CREATE UNIQUE INDEX hub_member_numbers ON hub_members(number);
