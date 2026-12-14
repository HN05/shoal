-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','app',0,X'89A26964A3617070A66E756D62657201A470617468AE2F636865636B6F7574732F617070A6736F75726365BE68747470733A2F2F666F7267652E6578616D706C652F7465616D2F617070A96C6173745F7573656403A46E616D65A3617070AE776F726B7370616365735F646972A92F726F6F742F617070AA7368617265645F75726CBE68747470733A2F2F666F7267652E6578616D706C652F7465616D2F617070A57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,name,contribution,record) VALUES ('app',1,'/checkouts/app','app',0,'{"source":"https://forge.example/team/app","last_used":3,"workspaces_dir":"/root/app","shared_url":"https://forge.example/team/app"}');
INSERT INTO agent_queue(seq,id,kind,state,job,handle) VALUES (1,'job-0','job','queued','{"default_branch":true,"job":{"id":7,"labels":["shoal"],"name":"rust","run":3},"lower_bound":12884901888,"run":{"commit":"abc","reference":"refs/pull/12/head","trigger":{"pull":{"number":12}},"url":"https://forge.example/team/repo/actions/runs/3","workflow":"ci.yml"},"space_ids":["work"]}','attempt-0');
INSERT INTO agent_queue(seq,id,kind,state,job,handle) VALUES (2,'job-1','job','queued','{"job":{"id":8,"labels":[],"name":"docs","run":4},"run":{"commit":"def","trigger":{"branch":"main"},"url":"https://forge.example/team/repo/actions/runs/4"}}','attempt-1');
INSERT INTO agent_queue(seq,id,kind,state,job,handle) VALUES (3,'job-2','job','queued','{"job":{"id":9,"labels":["shoal","large"],"name":"release","run":5},"run":{"commit":"fed","trigger":"other","url":"https://forge.example/team/repo/actions/runs/5"}}','attempt-2');
INSERT INTO agent_queue(seq,id,kind,repository_id,state,space_id,scope_space_id) VALUES (4,'launch-0','launch','app','queued','work','chat');
INSERT INTO agent_queue(seq,id,kind,state,scope_space_id) VALUES (5,'launch-1','launch','starting','chat');
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id) VALUES (6,'restore-0','restore','app','run-0','queued','work');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work','app',1,0,'{"name":"work","created_at":0}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('chat',2,0,'{"name":"chat","created_at":0}');
COMMIT;
