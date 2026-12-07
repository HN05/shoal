-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',1,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_space_copies(space_id,member_id,summary,handed_over,record) VALUES ('space-0','laptop','{"release":"0.26.1","message":{"name":"repo"}}',0,'{"number":3,"since":1}');
INSERT INTO hub_space_copies(space_id,member_id,summary,handed_over,record) VALUES ('space-1','laptop','{"message":{"name":"repo"}}',1,'{"number":3,"since":1}');
COMMIT;
