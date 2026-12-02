-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0'),('space-1','chat','space-1');
INSERT INTO space_agent_state(space_id,state,since,prompt_cache_expires_at,turn,interrupted)
    VALUES ('space-0','idle',1795721037,1795721337,3,1),
        ('space-1','working',1795721037,NULL,1,0);
