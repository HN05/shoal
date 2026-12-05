-- Rows as v0.21.0, the floor, wrote them:
-- launches in the shape they have now.
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,launch)
    VALUES ('global','trigger-0',0,'source','queued','work','{"key":"issue-12","launch":{"agent":"claude","base":"main","blockers":["12"],"branch":"fix","carried_copy":{"files":"0123456789abcdef0123456789abcdef01234567","name":"fix-copy"},"checkpoint":2,"ci":{"named":"https://forge.example/team/repo/actions/runs/3"},"copy":"current","directory":"/repo","disposable":true,"env":{"TERM":"xterm"},"fork":"session-1","forwarded":{"base_branch":"main","commit":"0123456789abcdef0123456789abcdef01234567","origin":"https://forge.example/team/repo.git","tracked_config":"[pr]\n"},"git_profile":"work","here":true,"in":{"space":"3"},"issue":"pick","machine":"laptop","mode":"worker","model":{"effort":"high","model":"opus"},"name":"Fix login","needs_this_machine":true,"now":true,"parent":"3","path":"/work/fix","permissions":{"admin":"deny","api_writes":"direct","ci_approve":"propose","daemon":"deny","decide":"deny","issue_open":"direct","issue_other_repositories":"deny","limits":"direct","merge":"gate","notifications":"direct","pr_open":"propose","pr_review":"propose","push":"deny","triggers":"deny","any_space":"propose","user_holds":"propose"},"pr":{"named":"12"},"priority":75,"prompt":"Start here","replace":true,"repository":"team/repo","setup":"repository","setup_env":{"PATH":"/usr/bin"},"skip_setup":true,"target":"https://forge.example/team/repo/issues/12","task":["Fix the login"],"unplaceable":"no terminal host"}}');
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,launch)
    VALUES ('global','trigger-1',1,'source','queued','work','{"key":null,"launch":{"ci":"pick","claim":"shared","copy":{"space":"4"},"fork_from":{"space":"4"},"forwarded":{},"in":"current","issue":{"named":"12"},"model":{"effort":"low"},"permissions":{"admin":"direct","decide":"direct","issue_open":"gate","issue_other_repositories":"gate","merge":"propose","push":"gate"},"pr":"pick","reads":["5"],"setup":"config"}}');
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,launch)
    VALUES ('global','trigger-2',2,'source','queued','work','{"key":"issue-12","launch":{"model":{"model":"sonnet"},"permissions":{"issue_other_repositories":"direct","pr_open":"direct","push":"direct"}}}');
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,launch)
    VALUES ('global','trigger-3',3,'source','queued','work','{"key":null,"launch":{"permissions":{"issue_other_repositories":"propose","push":"propose"}}}');
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,launch)
    VALUES ('global','trigger-4',4,'source','queued','work','{"key":"issue-12","launch":{"permissions":{"merge":"deny","pr_open":"gate"}}}');
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,launch)
    VALUES ('global','trigger-5',5,'source','queued','work','{"key":null,"launch":{}}');
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,launch)
    VALUES ('global','trigger-6',6,'source','queued','work','{"key":null,"launch":{"pooled":{"role":"claimed","space":{"id":"space-7","number":7}}}}');
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,launch)
    VALUES ('global','trigger-7',7,'source','queued','work','{"key":null,"launch":{"pooled":{"role":"waits"}}}');
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,launch)
    VALUES ('global','trigger-9',9,'source','queued','work','{"key":null,"launch":{"forwarded":{"source":{"kind":"trigger","name":"nightly"}}}}');
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,launch)
    VALUES ('global','trigger-10',10,'source','queued','work','{"key":"issue-12","launch":{"forwarded":{"source":{"kind":"manual"}}}}');
-- At runner migration 6, where a launch names its pooled space alone:
INSERT INTO trigger_runs(scope,name,origin,outcome,launch,record)
    VALUES ('global','trigger-8','source','queued','{"key":"issue-12","launch":{"pooled":{"id":"space-7","number":7}}}','{"at":8,"issue":null,"queue_entry":null,"reason":null,"space_id":"work"}');
