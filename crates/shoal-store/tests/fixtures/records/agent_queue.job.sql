-- Rows as v0.21.0, the floor, wrote them:
-- each job keeps its handle inside the waiting job.
INSERT INTO agent_queue(id,kind,name,agent,state,created_at,job)
    VALUES ('job-0','job','ci-0','','queued',1,'{"default_branch":true,"job":{"id":7,"labels":["shoal"],"name":"rust","run":3,"handle":"attempt-0"},"run":{"commit":"abc","reference":"refs/pull/12/head","trigger":{"pull":{"number":12}},"url":"https://forge.example/team/repo/actions/runs/3","workflow":"ci.yml"},"space_ids":["work"]}');
INSERT INTO agent_queue(id,kind,name,agent,state,created_at,job)
    VALUES ('job-1','job','ci-1','','queued',1,'{"job":{"id":8,"labels":[],"name":"docs","run":4,"handle":"attempt-1"},"run":{"commit":"def","trigger":{"branch":"main"},"url":"https://forge.example/team/repo/actions/runs/4"}}');
INSERT INTO agent_queue(id,kind,name,agent,state,created_at,job)
    VALUES ('job-2','job','ci-2','','queued',1,'{"job":{"id":9,"labels":["shoal","large"],"name":"release","run":5,"handle":"attempt-2"},"run":{"commit":"fed","trigger":"other","url":"https://forge.example/team/repo/actions/runs/5"}}');
