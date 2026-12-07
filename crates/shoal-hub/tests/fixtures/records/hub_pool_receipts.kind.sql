-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',NULL,NULL,'auto','{"name":"laptop","joined_at":1}');
COMMIT;
-- At hub migration 24, which makes the table:
INSERT INTO hub_pool_receipts(space_id,member_id) VALUES ('space-0','laptop');
