-- Rows as v0.21.0, the floor, wrote them: the job's fields in columns.
INSERT INTO repositories(id,path,source,last_used,name) VALUES ('repo','/repo','/repo',0,'repo');
INSERT INTO ci_job_reruns(run_url,job_id,job_name,repository_id,stopped_at,cut_off_by) VALUES ('https://forge.example/team/repo/actions/runs/7',12,'rust','repo',1700000000,'the machine going to sleep');
INSERT INTO ci_job_reruns(run_url,job_id,job_name,repository_id,stopped_at,cut_off_by) VALUES ('https://forge.example/team/repo/actions/runs/7',13,'lint','repo',1700000100,NULL);
