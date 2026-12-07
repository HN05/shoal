-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',1,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_kept_removed(space_id,member_id,keeps) VALUES ('gone','laptop','record');
INSERT INTO hub_kept_removed(space_id,member_id,keeps) VALUES ('gone','laptop','files');
COMMIT;
