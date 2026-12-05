-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','key-laptop',NULL,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_dark_lags(space_id,member_id,record) VALUES ('space-0','laptop','{"since":1700000000}');
INSERT INTO hub_dark_lags(space_id,member_id,record) VALUES ('space-1','laptop','{}');
COMMIT;
