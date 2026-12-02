-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0'),('space-1','chat','space-1');
INSERT INTO space_turn_retries(space_id,execution_id,failure,attempt,due_at,delivered,resets_at)
    VALUES ('space-0','agent-0','rate_limited',2,1795721037,0,1795720977),
        ('space-1','agent-1','overloaded',1,1795721037,1,NULL);
