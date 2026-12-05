-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','key-laptop',1,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_repositories(member_id,repository_id,summary) VALUES ('laptop','repo-0','{"message":{"name":"repo","lifetime":"lasting","seq":1}}');
INSERT INTO hub_repositories(member_id,repository_id,summary) VALUES ('laptop','repo-1','{"release":"0.22.1","message":{"tell":{"told":{}}}}');
COMMIT;
