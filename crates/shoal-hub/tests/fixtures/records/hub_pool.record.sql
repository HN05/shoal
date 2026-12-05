-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','key-laptop',NULL,NULL,'auto','{"name":"laptop","joined_at":1}');
COMMIT;
-- At hub migration 24, which makes the table anew:
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-0',1,'{"pooled_at":1700000000}','{"message":{}}');
