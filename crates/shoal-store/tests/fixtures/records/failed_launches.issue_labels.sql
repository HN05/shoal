-- Rows as v0.21.0, the floor, wrote them:
-- labels in the shape they have now.
INSERT INTO spaces(id,kind,name) VALUES ('chat-0','chat','chat-0');
INSERT INTO spaces(id,kind,name) VALUES ('chat-1','chat','chat-1');
INSERT INTO failed_launches(id,space_id,name,agent,plan,env,created_at,error,failed_at,issue_labels)
    VALUES ('failed-0','chat-0','failed-0','claude','{"launch":{"agent":"claude"}}','{}',0,'the agent did not start',0,'["bug","area/daemon"]');
INSERT INTO failed_launches(id,space_id,name,agent,plan,env,created_at,error,failed_at,issue_labels)
    VALUES ('failed-1','chat-1','failed-1','claude','{"launch":{"agent":"claude"}}','{}',1,'the agent did not start',1,'[]');
