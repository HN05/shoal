-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',1,NULL,NULL,NULL,0,'{"name":"Fix login","mode":"worker","created_at":1}',NULL);
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work/0','topic','ready','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','refs/heads/main','/git/0',1,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat','repo',2,'{"push":"deny"}',NULL,NULL,1,'{"name":"plan","mode":"chat","created_at":2}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('loose',NULL,3,NULL,NULL,'/notes',0,'{"name":"notes","created_at":3}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('seed','repo',4,NULL,NULL,NULL,0,'{"name":"seed build","created_at":4,"hidden":true}','seed_build');
COMMIT;
-- At core migration 449, which gave spaces CI jobs as tasks.
INSERT INTO spaces(id,repository_id,number,record,task) VALUES ('job','repo',5,'{"name":"CI job","created_at":5,"hidden":true}','ci_job');
