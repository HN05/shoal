-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',1,NULL,'auto','{"name":"laptop","joined_at":1}');
COMMIT;
-- At hub migration 28
BEGIN;
INSERT INTO hub_repository_numbers(number,origin,member_id,repository_id) VALUES (1,'git@forge.example:team/repo.git',NULL,NULL);
INSERT INTO hub_repository_numbers(number,origin,member_id,repository_id) VALUES (2,NULL,'laptop','repo-1');
INSERT INTO hub_repositories(member_id,repository_id,number,summary) VALUES ('laptop','repo-0',1,'{"release":"0.26.1","message":{"name":"repo"}}');
INSERT INTO hub_repositories(member_id,repository_id,number,summary) VALUES ('laptop','repo-1',NULL,'{"message":{"name":"repo"}}');
COMMIT;
