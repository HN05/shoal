-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO spaces(id,kind,name) VALUES ('chat-0','chat','chat-0'),('chat-1','chat','chat-1');
INSERT INTO failed_launches(id,space_id,name,agent,issue_title,plan,env,created_at,mode,
        scope_space_id,error,failed_at)
    VALUES ('failed-0','chat-0','fix-login','claude','Fix the login','{"launch":{"issue":{"url":"https://forge.example/team/repo/issues/7","title":"Fix the login","labels":[]},"agent":"claude"}}','{}',1795721037,
        'worker','coordinator','setup failed',1795721040);
INSERT INTO failed_launches(id,space_id,name,agent,plan,env,created_at,error,failed_at)
    VALUES ('failed-1','chat-1','fix-login','claude','{"launch":{"agent":"claude"}}','{}',
        1795721037,'setup failed',1795721040);
