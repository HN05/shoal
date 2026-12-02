-- Rows as v0.21.0, the floor, wrote them:
-- each plan's launch names its agent and its issue whole.
INSERT INTO spaces(id,kind,name) VALUES ('chat-0','chat','chat-0');
INSERT INTO spaces(id,kind,name) VALUES ('chat-1','chat','chat-1');
INSERT INTO spaces(id,kind,name) VALUES ('chat-2','chat','chat-2');
INSERT INTO spaces(id,kind,name) VALUES ('chat-3','chat','chat-3');
INSERT INTO failed_launches(id,space_id,name,agent,plan,env,created_at,error,failed_at)
    VALUES ('failed-0','chat-0','failed-0','claude','{"launch":{"args":["--fast"],"env":{"TERM":"xterm"},"fork":"parent-session","here":true,"issue":{"url":"https://forge.example/team/repo/issues/7","title":"Fix the login","labels":["bug"]},"model":{"effort":"high","model":"opus"},"now":true,"prompt":"Fix the login","replace":true,"run":"https://forge.example/team/repo/actions/runs/3","agent":"claude"},"pr":"12"}','{}',0,'the agent did not start',0);
INSERT INTO failed_launches(id,space_id,name,agent,plan,env,created_at,error,failed_at)
    VALUES ('failed-1','chat-1','failed-1','claude','{"launch":{"model":{"model":"sonnet"},"agent":"claude"}}','{}',1,'the agent did not start',1);
INSERT INTO failed_launches(id,space_id,name,agent,plan,env,created_at,error,failed_at)
    VALUES ('failed-2','chat-2','failed-2','claude','{"launch":{"model":{"effort":"low"},"agent":"claude"}}','{}',2,'the agent did not start',2);
INSERT INTO failed_launches(id,space_id,name,agent,plan,env,created_at,error,failed_at)
    VALUES ('failed-3','chat-3','failed-3','claude','{"launch":{"agent":"claude"}}','{}',3,'the agent did not start',3);
