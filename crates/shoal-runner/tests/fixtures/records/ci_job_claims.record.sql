-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('ci-0','/work/ci-0','ci-0','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('ci-1','/work/ci-1','ci-1','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('ci-2','/work/ci-2','ci-2','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('ci-0','repo',1,NULL,NULL,NULL,0,'{"name":"ci-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('ci-1','repo',2,NULL,NULL,NULL,0,'{"name":"ci-1","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('ci-2','repo',3,NULL,NULL,NULL,0,'{"name":"ci-2","created_at":0}',NULL);
INSERT INTO ci_jobs(id,repository_id,workspace_id) VALUES ('job-0','repo','ci-0');
INSERT INTO ci_jobs(id,repository_id,workspace_id) VALUES ('job-1','repo','ci-1');
INSERT INTO ci_jobs(id,repository_id,workspace_id) VALUES ('job-2','repo','ci-2');
INSERT INTO ci_job_claims(id,record) VALUES ('job-0','{"job":{"default_branch":true,"job":{"id":7,"labels":["shoal"],"name":"rust","run":3},"run":{"commit":"abc","reference":"refs/pull/12/head","trigger":{"pull":{"number":12}},"url":"https://forge.example/team/repo/actions/runs/3","workflow":"ci.yml"},"space_ids":["work"]},"handle":"attempt-0","started_at":1700000000,"launched_at":1700000010,"execution_id":"execution-1","runner_id":77,"peak_memory":6000000,"usage_recorded":true,"cut_short":true,"oom_killed":true,"taken":true}');
INSERT INTO ci_job_claims(id,record) VALUES ('job-1','{"job":{"job":{"id":8,"labels":[],"name":"docs","run":4},"run":{"commit":"def","trigger":{"branch":"main"},"url":"https://forge.example/team/repo/actions/runs/4"}},"handle":"attempt-1","started_at":1700000100,"launched_at":null,"execution_id":null,"runner_id":null,"peak_memory":null,"usage_recorded":false,"cut_short":false,"oom_killed":false,"taken":false}');
INSERT INTO ci_job_claims(id,record) VALUES ('job-2','{"job":{"job":{"id":9,"labels":["shoal","large"],"name":"release","run":5},"run":{"commit":"fed","trigger":"other","url":"https://forge.example/team/repo/actions/runs/5"}},"handle":"attempt-2","started_at":1700000200,"launched_at":null,"execution_id":null,"runner_id":null,"peak_memory":null,"usage_recorded":false,"cut_short":false,"oom_killed":false,"taken":false}');
COMMIT;
