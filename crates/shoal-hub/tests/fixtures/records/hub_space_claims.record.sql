-- Rows as v0.21.0, the floor, wrote them: a claim without a record, which
-- hub migration 25 gives one taken before every revision.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
INSERT INTO hub_space_claims(space_id,member_id) VALUES ('space-0','laptop');
