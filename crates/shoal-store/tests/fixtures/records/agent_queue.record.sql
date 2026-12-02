-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO spaces(id,kind,name) VALUES ('work','chat','work');
INSERT INTO agent_queue(id,kind,name,agent,issue_title,plan,env,state,created_at,seen_at,
        base_branch,mode,stop_reason,wakes_when,starts_at_once)
    VALUES ('launch-0','launch','fix-login','claude','Fix the login','{"launch":{"issue":{"url":"https://forge.example/team/repo/issues/7","title":"Fix the login","labels":[]},"agent":"claude"}}','{}','starting',
        1795721037,1795721040,'main','worker','memory is low','memory is free',1);
INSERT INTO agent_queue(id,kind,name,agent,execution_id,state,created_at,space_id)
    VALUES ('restore-0','restore','restore','codex','run','queued',1795721037,'work');
