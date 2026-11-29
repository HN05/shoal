-- Rows as v0.21.0, the floor, wrote them:
-- each plan's launch names its agent and its issue whole.
INSERT INTO agent_queue(id,kind,name,agent,plan,env,state,created_at)
    VALUES ('launch-0','launch','launch-0','claude','{"launch":{"args":["--fast"],"env":{"TERM":"xterm"},"fork":"parent-session","here":true,"issue":{"url":"https://forge.example/team/repo/issues/7","title":"Fix the login","labels":["bug"]},"model":{"effort":"high","model":"opus"},"now":true,"prompt":"Fix the login","replace":true,"run":"https://forge.example/team/repo/actions/runs/3","agent":"claude"},"pr":"12"}','{}','queued',0);
INSERT INTO agent_queue(id,kind,name,agent,plan,env,state,created_at)
    VALUES ('launch-1','launch','launch-1','claude','{"launch":{"model":{"model":"sonnet"},"agent":"claude"}}','{}','queued',1);
INSERT INTO agent_queue(id,kind,name,agent,plan,env,state,created_at)
    VALUES ('launch-2','launch','launch-2','claude','{"launch":{"model":{"effort":"low"},"agent":"claude"}}','{}','queued',2);
INSERT INTO agent_queue(id,kind,name,agent,plan,env,state,created_at)
    VALUES ('launch-3','launch','launch-3','claude','{"launch":{"agent":"claude"}}','{}','queued',3);
