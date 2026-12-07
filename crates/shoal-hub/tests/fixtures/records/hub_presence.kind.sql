-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',NULL,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_presence(member_id,started_at,ended_at) VALUES ('laptop',1700000000,1700000600);
COMMIT;
