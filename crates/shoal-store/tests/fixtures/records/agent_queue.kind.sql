-- Rows as v0.26.1, the floor, wrote them: a CI job of each shape, a launch
-- in a space of a repository, a starting launch scoped to a chat, and a
-- restore.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('app','/checkouts/app','app',0,'{"source":"https://forge.example/team/app","last_used":3,"workspaces_dir":"/root/app","shared_url":"https://forge.example/team/app"}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','app',1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat',NULL,2,NULL,NULL,NULL,0,'{"name":"chat","created_at":0}',NULL);
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (1,'job-0','job',NULL,NULL,'queued',NULL,'{"default_branch":true,"job":{"id":7,"labels":["shoal"],"name":"rust","run":3},"lower_bound":12884901888,"run":{"commit":"abc","reference":"refs/pull/12/head","trigger":{"pull":{"number":12}},"url":"https://forge.example/team/repo/actions/runs/3","workflow":"ci.yml"},"space_ids":["work"]}','attempt-0',NULL);
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (2,'job-1','job',NULL,NULL,'queued',NULL,'{"job":{"id":8,"labels":[],"name":"docs","run":4},"run":{"commit":"def","trigger":{"branch":"main"},"url":"https://forge.example/team/repo/actions/runs/4"}}','attempt-1',NULL);
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (3,'job-2','job',NULL,NULL,'queued',NULL,'{"job":{"id":9,"labels":["shoal","large"],"name":"release","run":5},"run":{"commit":"fed","trigger":"other","url":"https://forge.example/team/repo/actions/runs/5"}}','attempt-2',NULL);
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (4,'launch-0','launch','app',NULL,'queued','work',NULL,NULL,'chat');
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (5,'launch-1','launch',NULL,NULL,'starting',NULL,NULL,NULL,'chat');
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (6,'restore-0','restore','app','run-0','queued','work',NULL,NULL,NULL);
COMMIT;
