-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo','repo',0,'{"source":"/repo","last_used":0,"workspaces_dir":null,"shared_url":null}');
INSERT INTO ci_job_reruns(run_url,job_id,repository_id,record) VALUES ('https://forge.example/team/repo/actions/runs/7',12,'repo','{"name":"rust","stopped_at":1700000000,"cut_off_by":"the machine going to sleep"}');
INSERT INTO ci_job_reruns(run_url,job_id,repository_id,record) VALUES ('https://forge.example/team/repo/actions/runs/7',13,'repo','{"name":"lint","stopped_at":1700000100,"cut_off_by":null}');
COMMIT;
