-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (1,'job-0','job',NULL,NULL,'queued',NULL,'{"default_branch":true,"job":{"id":7,"labels":["shoal"],"name":"rust","run":3},"lower_bound":12884901888,"run":{"commit":"abc","reference":"refs/pull/12/head","trigger":{"pull":{"number":12}},"url":"https://forge.example/team/repo/actions/runs/3","workflow":"ci.yml"},"space_ids":["work"]}','attempt-0',NULL);
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (2,'job-1','job',NULL,NULL,'queued',NULL,'{"job":{"id":8,"labels":[],"name":"docs","run":4},"run":{"commit":"def","trigger":{"branch":"main"},"url":"https://forge.example/team/repo/actions/runs/4"}}','attempt-1',NULL);
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (3,'job-2','job',NULL,NULL,'queued',NULL,'{"job":{"id":9,"labels":["shoal","large"],"name":"release","run":5},"run":{"commit":"fed","trigger":"other","url":"https://forge.example/team/repo/actions/runs/5"}}','attempt-2',NULL);
COMMIT;
