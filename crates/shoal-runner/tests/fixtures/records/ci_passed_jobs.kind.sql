-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo','repo',0,'{"source":"/repo","last_used":0,"workspaces_dir":null,"shared_url":null}');
INSERT INTO ci_passed_jobs(repository_id,handle) VALUES ('repo','https://forge.example/team/repo/actions/runs/7/jobs/12');
COMMIT;
