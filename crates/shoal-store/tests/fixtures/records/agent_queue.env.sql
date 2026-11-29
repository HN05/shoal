-- Rows as v0.21.0, the floor, wrote them:
-- environments in the shape they have now.
INSERT INTO agent_queue(id,kind,name,agent,plan,env,state,created_at)
    VALUES ('launch-0','launch','launch-0','claude','{"launch":{"agent":"claude"}}','{"TERM":"xterm"}','queued',0);
INSERT INTO agent_queue(id,kind,name,agent,plan,env,state,created_at)
    VALUES ('launch-1','launch','launch-1','claude','{"launch":{"agent":"claude"}}','{}','queued',1);
