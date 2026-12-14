-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO agent_queue(seq,id,kind,state,job,handle) VALUES (1,'job-0','job','queued','{"default_branch":true,"job":{"id":7,"labels":["shoal"],"name":"rust","run":3},"lower_bound":12884901888,"run":{"commit":"abc","reference":"refs/pull/12/head","trigger":{"pull":{"number":12}},"url":"https://forge.example/team/repo/actions/runs/3","workflow":"ci.yml"},"space_ids":["work"]}','attempt-0');
INSERT INTO agent_queue(seq,id,kind,state,job,handle) VALUES (2,'job-1','job','queued','{"job":{"id":8,"labels":[],"name":"docs","run":4},"run":{"commit":"def","trigger":{"branch":"main"},"url":"https://forge.example/team/repo/actions/runs/4"}}','attempt-1');
INSERT INTO agent_queue(seq,id,kind,state,job,handle) VALUES (3,'job-2','job','queued','{"job":{"id":9,"labels":["shoal","large"],"name":"release","run":5},"run":{"commit":"fed","trigger":"other","url":"https://forge.example/team/repo/actions/runs/5"}}','attempt-2');
COMMIT;
