-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO workspaces(id,path,state,base_commit,git_dir,setup_finished,start_commit,made_for,setup_skipped,record) VALUES ('work-0','/work/0','ready','cccccccccccccccccccccccccccccccccccccccc','/git/0',0,'dddddddddddddddddddddddddddddddddddddddd','{"ref":"v1.0"}',0,'{}');
INSERT INTO workspaces(id,path,state,base_commit,git_dir,setup_finished,start_commit,made_for,setup_skipped,record) VALUES ('work-1','/work/1','ready','cccccccccccccccccccccccccccccccccccccccc','/git/1',0,'dddddddddddddddddddddddddddddddddddddddd','{"pr":7}',0,'{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work-1','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work-0','repo',1,0,'{"name":"work-0","created_at":0}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work-1','repo',2,0,'{"name":"work-1","created_at":0}');
COMMIT;
