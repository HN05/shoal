-- Rows as core migration 408, which handed the table over, wrote them: the
-- claim's values in columns beside the core row.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('ci-0','/work/ci-0','ci-0','ready','abc','/admin');
INSERT INTO spaces(id,repository_id,name,number) VALUES ('ci-0','repo','ci-0',1);
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('ci-1','/work/ci-1','ci-1','ready','abc','/admin');
INSERT INTO spaces(id,repository_id,name,number) VALUES ('ci-1','repo','ci-1',2);
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('ci-2','/work/ci-2','ci-2','ready','abc','/admin');
INSERT INTO spaces(id,repository_id,name,number) VALUES ('ci-2','repo','ci-2',3);
COMMIT;
INSERT INTO ci_jobs(id,repository_id,workspace_id) VALUES ('job-0','repo','ci-0');
INSERT INTO ci_jobs(id,repository_id,workspace_id) VALUES ('job-1','repo','ci-1');
INSERT INTO ci_jobs(id,repository_id,workspace_id) VALUES ('job-2','repo','ci-2');
INSERT INTO ci_job_claims(id,repository_id,workspace_id,execution_id,job,handle,started_at,
        launched_at,peak_memory,usage_recorded,runner_id,cut_short,oom_killed,taken)
    VALUES ('job-0','repo','ci-0','execution-1','{"default_branch":true,"job":{"id":7,"labels":["shoal"],"name":"rust","run":3},"run":{"commit":"abc","reference":"refs/pull/12/head","trigger":{"pull":{"number":12}},"url":"https://forge.example/team/repo/actions/runs/3","workflow":"ci.yml"},"space_ids":["work"]}',
        'attempt-0',1700000000,1700000010,6000000,1,77,1,1,1);
INSERT INTO ci_job_claims(id,repository_id,workspace_id,job,handle,started_at)
    VALUES ('job-1','repo','ci-1','{"job":{"id":8,"labels":[],"name":"docs","run":4},"run":{"commit":"def","trigger":{"branch":"main"},"url":"https://forge.example/team/repo/actions/runs/4"}}',
        'attempt-1',1700000100);
INSERT INTO ci_job_claims(id,repository_id,workspace_id,job,handle,started_at)
    VALUES ('job-2','repo','ci-2','{"job":{"id":9,"labels":["shoal","large"],"name":"release","run":5},"run":{"commit":"fed","trigger":"other","url":"https://forge.example/team/repo/actions/runs/5"}}',
        'attempt-2',1700000200);
