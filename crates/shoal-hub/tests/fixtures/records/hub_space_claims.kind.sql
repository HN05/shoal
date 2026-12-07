-- Rows as v0.26.1, the floor, wrote them: a claim without a record, which
-- hub migration 27 gives one taken before every revision.
INSERT INTO hub_members(id,kind,public_key,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE','{"name":"laptop","joined_at":1}');
INSERT INTO hub_space_claims(space_id,member_id) VALUES ('space-0','laptop');
