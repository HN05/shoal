-- Rows as v0.21.0, the floor, wrote them:
-- each job keeps its handle inside the waiting job.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('ci-0','/work/ci-0','ci-0','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name) VALUES ('ci-0','workspace','repo','ci-0');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('ci-1','/work/ci-1','ci-1','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name) VALUES ('ci-1','workspace','repo','ci-1');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('ci-2','/work/ci-2','ci-2','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name) VALUES ('ci-2','workspace','repo','ci-2');
COMMIT;
INSERT INTO ci_jobs(id,repository_id,workspace_id,job,started_at)
    VALUES ('job-0','repo','ci-0','{"default_branch":true,"job":{"id":7,"labels":["shoal"],"name":"rust","run":3,"handle":"attempt-0"},"run":{"commit":"abc","reference":"refs/pull/12/head","trigger":{"pull":{"number":12}},"url":"https://forge.example/team/repo/actions/runs/3","workflow":"ci.yml"},"space_ids":["work"]}',1);
INSERT INTO ci_jobs(id,repository_id,workspace_id,job,started_at)
    VALUES ('job-1','repo','ci-1','{"job":{"id":8,"labels":[],"name":"docs","run":4,"handle":"attempt-1"},"run":{"commit":"def","trigger":{"branch":"main"},"url":"https://forge.example/team/repo/actions/runs/4"}}',1);
INSERT INTO ci_jobs(id,repository_id,workspace_id,job,started_at)
    VALUES ('job-2','repo','ci-2','{"job":{"id":9,"labels":["shoal","large"],"name":"release","run":5,"handle":"attempt-2"},"run":{"commit":"fed","trigger":"other","url":"https://forge.example/team/repo/actions/runs/5"}}',1);
