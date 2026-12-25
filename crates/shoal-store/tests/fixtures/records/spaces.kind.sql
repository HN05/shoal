-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,setup_skipped,record) VALUES ('work','/work/0','topic','ready','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','refs/heads/main','/git/0',1,0,'{}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work','repo',1,0,'{"name":"Fix login","labels":["ios"],"mode":"worker","created_at":1,"agent_started":true}');
INSERT INTO spaces(id,repository_id,number,narrowing,disposable,record) VALUES ('chat','repo',2,'{"push":"deny"}',1,'{"name":"plan","mode":"chat","created_at":2}');
INSERT INTO spaces(id,number,root_dir,disposable,record) VALUES ('loose',3,'/notes',0,'{"name":"notes","created_at":3}');
INSERT INTO spaces(id,repository_id,number,disposable,record,task) VALUES ('seed','repo',4,0,'{"name":"seed build","created_at":4,"hidden":true}','seed_build');
INSERT INTO spaces(id,repository_id,number,disposable,record,task) VALUES ('job','repo',5,0,'{"name":"CI job","created_at":5,"hidden":true}','ci_job');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('moved','repo',6,0,'{"name":"moved","created_at":6,"previous_directory":{"worktree":"work"}}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('back','repo',7,0,'{"name":"back","created_at":7,"previous_directory":"checkout"}');
COMMIT;
