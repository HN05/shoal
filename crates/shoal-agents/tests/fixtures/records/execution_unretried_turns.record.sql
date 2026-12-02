-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0');
INSERT INTO executions(id,space_id,state)
    VALUES ('agent-0','space-0','running'),
        ('agent-1','space-0','running'),
        ('agent-2','space-0','running'),
        ('agent-3','space-0','running');
INSERT INTO execution_unretried_turns(execution_id,failure)
    VALUES ('agent-0','rate_limited'),
        ('agent-1','overloaded'),
        ('agent-2','server_error'),
        ('agent-3','other');
