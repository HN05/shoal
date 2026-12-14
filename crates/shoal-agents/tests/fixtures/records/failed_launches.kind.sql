-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('chat-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('chat-1','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('chat-2','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('chat-3','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','app',0,X'89A26964A3617070A66E756D62657201A470617468AE2F636865636B6F7574732F617070A6736F75726365BE68747470733A2F2F666F7267652E6578616D706C652F7465616D2F617070A96C6173745F7573656403A46E616D65A3617070AE776F726B7370616365735F646972A92F726F6F742F617070AA7368617265645F75726CBE68747470733A2F2F666F7267652E6578616D706C652F7465616D2F617070A57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,name,contribution,record) VALUES ('app',1,'/checkouts/app','app',0,'{"source":"https://forge.example/team/app","last_used":3,"workspaces_dir":"/root/app","shared_url":"https://forge.example/team/app"}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('chat-0',1,0,'{"name":"chat-0","created_at":0}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('chat-1',2,0,'{"name":"chat-1","created_at":0}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('chat-2',3,0,'{"name":"chat-2","created_at":0}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('chat-3',4,0,'{"name":"chat-3","created_at":0}');
INSERT INTO failed_launches(id,space_id,repository_id,issue_labels,plan,env,narrowing,priority,source,record) VALUES ('failed-0','chat-0','app','["bug","area/daemon"]','{"launch":{"args":["--fast"],"env":{"TERM":"xterm"},"fork":"parent-session","here":true,"issue":"https://forge.example/team/repo/issues/7","model":{"effort":"high","model":"opus"},"now":true,"prompt":"Fix the login","replace":true,"run":"https://forge.example/team/repo/actions/runs/3"},"pr":"12"}','{"TERM":"xterm"}','{"merge":"gate","push":"propose"}',80,'{"kind":"trigger","name":"nightly"}','{"name":"fix-login","agent":"claude","created_at":1795721037,"mode":"worker","issue_title":"Fix the login","scope":"coordinator","error":"its space left this machine, where shoal resume queues it again","set_aside":"left","failed_at":1795721040}');
INSERT INTO failed_launches(id,space_id,issue_labels,plan,env,narrowing,source,record) VALUES ('failed-1','chat-1','[]','{"launch":{"model":{"model":"sonnet"}}}','{}','{"control_any_space":"propose"}','{"kind":"manual"}','{"name":"fix-login","agent":"claude","created_at":1795721037,"error":"setup failed","failed_at":1795721040}');
INSERT INTO failed_launches(id,space_id,plan,env,record) VALUES ('failed-2','chat-2','{"launch":{"model":{"effort":"low"}}}','{}','{"name":"fix-login","agent":"claude","created_at":1795721037,"error":"it waits for the resume of its restored space''s agents","set_aside":"restored","blockers":["https://forge.example/team/repo/pulls/4",{"space":"dependency"}],"assignment_blockers":[["https://forge.example/team/repo/pulls/4"]],"failed_at":1795721040}');
INSERT INTO failed_launches(id,space_id,plan,env,record) VALUES ('failed-3','chat-3','{"launch":{}}','{}','{"name":"fix-login","agent":"claude","created_at":1795721037,"error":"setup failed","failed_at":1795721040}');
COMMIT;
