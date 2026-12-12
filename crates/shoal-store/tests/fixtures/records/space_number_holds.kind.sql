-- Rows as v0.26.1, the floor, wrote them: core migration 456 holds the
-- number of a request its repository owns.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO access_requests(id,space_id,repository_id,proposer_id,target_key,name,status,decider,record,active,number,space_number) VALUES ('request-1',NULL,'repo','gone','pr_open','pr','pending','00000000-0000-0000-0000-000000000000','{}',1,1,7);
COMMIT;
