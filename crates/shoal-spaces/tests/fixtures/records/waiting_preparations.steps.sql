-- Rows as v0.21.0, the floor, wrote them: the shape they keep.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-0','workspace','repo','work-0',1);
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work-0','/work/0','topic-0','preparing','cccccccccccccccccccccccccccccccccccccccc','/git/0');
INSERT INTO waiting_preparations(workspace_id,steps,env,for_agent,waits)
    VALUES ('work-0','{"agent":{"agent":"claude","args":["--verbose"],"env":{"CI":"1"},"fork":"s1","here":true,"issue":{"labels":["bug"],"title":"Fix it","url":"https://forge.example/team/repo/issues/3"},"mode":"worker","model":{"effort":"high","model":"opus"},"narrowing":{"admin":"direct","api_writes":"deny","ci_approve":"direct","daemon":"propose","decide":"direct","issue_open":"propose","issue_other_repositories":"deny","limits":"deny","merge":"direct","notifications":"deny","pr_open":"gate","pr_review":"propose","push":"deny","triggers":"deny","any_space":"propose","user_holds":"propose"},"now":true,"prompt":"Fix it","replace":true,"run":"https://forge.example/team/repo/actions/runs/6","source":{"kind":"trigger","name":"nightly"}},"post_setup":true,"pr":"12","setup":true}',NULL,0,'{"for":"disk"}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-1','workspace','repo','work-1',2);
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work-1','/work/1','topic-1','preparing','cccccccccccccccccccccccccccccccccccccccc','/git/1');
INSERT INTO waiting_preparations(workspace_id,steps,env,for_agent,waits)
    VALUES ('work-1','{"post_setup":false,"pr":"https://forge.example/team/repo/pulls/4","setup":false,"waiting":{"agent":"codex","issue":{"title":"Other","url":"https://forge.example/team/repo/issues/5"},"model":{"model":"gpt"},"narrowing":{"issue_open":"gate","issue_other_repositories":"propose","notifications":"direct","push":"propose"},"prompt":null,"source":{"kind":"manual"}}}',NULL,0,'{"for":"disk"}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-2','workspace','repo','work-2',3);
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work-2','/work/2','topic-2','preparing','cccccccccccccccccccccccccccccccccccccccc','/git/2');
INSERT INTO waiting_preparations(workspace_id,steps,env,for_agent,waits)
    VALUES ('work-2','{"agent":{"agent":"codex","model":{"effort":"low"},"narrowing":{"issue_open":"direct","issue_other_repositories":"gate","push":"gate"},"prompt":null},"post_setup":false,"setup":true,"waiting":{"agent":"claude","narrowing":{"issue_other_repositories":"direct","push":"direct"},"prompt":null}}',NULL,0,'{"for":"disk"}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-3','workspace','repo','work-3',4);
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work-3','/work/3','topic-3','preparing','cccccccccccccccccccccccccccccccccccccccc','/git/3');
INSERT INTO waiting_preparations(workspace_id,steps,env,for_agent,waits)
    VALUES ('work-3','{"agent":{"agent":"claude","prompt":null},"post_setup":true,"setup":true,"waiting":{"agent":"claude","narrowing":{"issue_open":"deny","merge":"propose"},"prompt":null}}',NULL,0,'{"for":"disk"}');
INSERT INTO spaces(id,kind,repository_id,name,number)
    VALUES ('work-4','workspace','repo','work-4',5);
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work-4','/work/4','topic-4','preparing','cccccccccccccccccccccccccccccccccccccccc','/git/4');
INSERT INTO waiting_preparations(workspace_id,steps,env,for_agent,waits)
    VALUES ('work-4','{"agent":{"agent":"claude","pooled":"claimed","prompt":null},"post_setup":true,"setup":true,"waiting":{"agent":"claude","pooled":"waits","prompt":null}}',NULL,0,'{"for":"disk"}');
