-- Rows as v0.21.0, the floor, wrote them:
-- sources in the shape they have now.
INSERT INTO agent_queue(id,kind,name,agent,plan,env,state,created_at,source)
    VALUES ('launch-0','launch','launch-0','claude','{"launch":{"agent":"claude"}}','{}','queued',0,'{"kind":"manual"}');
INSERT INTO agent_queue(id,kind,name,agent,plan,env,state,created_at,source)
    VALUES ('launch-1','launch','launch-1','claude','{"launch":{"agent":"claude"}}','{}','queued',1,'{"kind":"trigger","name":"nightly"}');
