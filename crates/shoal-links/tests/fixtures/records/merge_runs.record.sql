-- Rows as v0.21.0, the floor, wrote them: the lookup's branch, time and
-- runs in columns.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO merge_runs(space_id,pr_url,merge_commit,branch,merged_at,runs)
    VALUES ('work','https://forge.example/team/repo/pulls/12','commit-0','main',1,'["https://forge.example/team/repo/actions/runs/3"]');
INSERT INTO merge_runs(space_id,pr_url,merge_commit,branch,merged_at,runs)
    VALUES ('work','https://forge.example/team/repo/pulls/12','commit-1','main',1,'[]');
