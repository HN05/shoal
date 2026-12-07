-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','worker','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',3,NULL,NULL,NULL,0,'{"name":"worker","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO merge_runs(space_id,pr_url,remote_url,merge_commit,looking,ended,record) VALUES ('work','https://forge.example/team/repo/pulls/12',NULL,'commit-0',1,0,'{"branch":"main","merged_at":1,"runs":["https://forge.example/team/repo/actions/runs/3"]}');
INSERT INTO merge_runs(space_id,pr_url,remote_url,merge_commit,looking,ended,record) VALUES ('work','https://forge.example/team/repo/pulls/12',NULL,'commit-1',1,0,'{"branch":"main","merged_at":1,"runs":[]}');
INSERT INTO merge_runs(space_id,pr_url,remote_url,merge_commit,looking,ended,record) VALUES ('work',NULL,'https://forge.example/team/repo.git','commit-2',0,0,'{"branch":"main","merged_at":2,"runs":["https://forge.example/team/repo/actions/runs/4"]}');
INSERT INTO merge_runs(space_id,pr_url,remote_url,merge_commit,looking,ended,record) VALUES ('work','https://forge.example/team/repo/pulls/13',NULL,'commit-3',0,1,'{"branch":"main","merged_at":3,"runs":[]}');
COMMIT;
