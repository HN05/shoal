-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('work-0','/work/0','topic-0','ready','cccccccccccccccccccccccccccccccccccccccc','/git/0',0,0,'{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('work-1','/work/1','topic-1','failed','cccccccccccccccccccccccccccccccccccccccc','/git/1',0,0,'{"active_at":5,"copy":{"from":"source","checkpoint":2,"starting_checkpoint":1,"index":"cccccccccccccccccccccccccccccccccccccccc"},"error":"setup failed","observed_branch":"topic-1","lifecycle_generation":3}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('work-2','/work/2','topic-2','ready','cccccccccccccccccccccccccccccccccccccccc','/git/2',0,0,'{"copy":{"from":"source","starting_checkpoint":3},"observed_branch":"topic-2","labels":["ios"]}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('work-3','/work/3','topic-3','removing','cccccccccccccccccccccccccccccccccccccccc','/git/3',0,0,'{"removal_directory":"1:2"}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work-1','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work-2','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work-0','repo',1,0,'{"name":"work-0","created_at":0}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work-1','repo',2,0,'{"name":"work-1","created_at":0}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work-2','repo',3,0,'{"name":"work-2","created_at":0}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work-3','repo',4,0,'{"name":"work-3"}');
COMMIT;
