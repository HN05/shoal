-- The spaces that had something to do before a dark machine's shutdown
-- stopped their agents, as its notice named them.
CREATE TABLE hub_dark_busy (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id)
);
CREATE INDEX hub_dark_busy_member ON hub_dark_busy(member_id);
