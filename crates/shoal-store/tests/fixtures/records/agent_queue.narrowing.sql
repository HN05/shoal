-- Rows as v0.21.0, the floor, wrote them:
-- narrowings in the shape they have now.
INSERT INTO agent_queue(id,kind,name,agent,plan,env,state,created_at,narrowing)
    VALUES ('launch-0','launch','launch-0','claude','{"launch":{"agent":"claude"}}','{}','queued',0,'{"merge":"deny","push":"propose"}');
