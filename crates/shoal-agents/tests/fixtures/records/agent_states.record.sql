-- Rows as core migration 410, which created the table, wrote them.
INSERT INTO spaces(id,name) VALUES ('space-0','space-0'),('space-1','space-1');
INSERT INTO space_agent_state(space_id,state) VALUES ('space-0','idle'),('space-1','working');
INSERT INTO agent_states(space_id,record)
    VALUES ('space-0','{"since":1795721037,"prompt_cache_expires_at":1795721337,"interrupted":true}'),
        ('space-1','{"since":1795721037}');
