-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','key-laptop',1,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_spaces(space_id,member_id,summary,record) VALUES ('space-0','laptop','{"message":{"lifetime":"lasting","name":"repo","seq":1}}','{"number":3,"reported_at":1}');
INSERT INTO hub_spaces(space_id,member_id,summary,record) VALUES ('space-1','laptop','{"release":"0.22.1","message":{"tell":{"told":{}}}}','{"number":4,"reported_at":2}');
COMMIT;
