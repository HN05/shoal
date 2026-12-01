-- The spaces of each dark machine whose takeover the hub tried, which it
-- does not try again before that machine's link opens.
CREATE TABLE hub_dark_tried (
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    space_id TEXT NOT NULL,
    PRIMARY KEY (member_id, space_id)
);
