-- A claim records the revision the hub took it in, so a report releases
-- only the claims taken before the answer its machine heard. Each existing
-- claim counts as taken before every revision, so the next such report
-- weighs it.
CREATE TABLE hub_revisions (revision INTEGER PRIMARY KEY AUTOINCREMENT);
CREATE TABLE hub_space_claims_record (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO hub_space_claims_record(space_id, member_id, record)
    SELECT space_id, member_id, json_object('claimed_in', 0)
    FROM hub_space_claims;
DROP TABLE hub_space_claims;
ALTER TABLE hub_space_claims_record RENAME TO hub_space_claims;
