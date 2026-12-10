-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',NULL,NULL,'auto','{"name":"laptop","joined_at":1}');
COMMIT;
-- At hub migration 24, which makes the table anew:
INSERT INTO hub_pool(space_id,number,granted_to,granted_at,record,task) VALUES ('space-0',1,'laptop',1700000060,'{"pooled_at":1700000000}','{"release":"0.22.1","message":{"name":"repo"}}');
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-1',2,'{"pooled_at":1700000000}','{"message":{"name":"repo"}}');
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-2',3,'{"pooled_at":1700000000,"stopped":true}','{"message":{"name":"repo"}}');
