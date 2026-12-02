-- Rows as core migration 328, which created the table, wrote them.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0');
INSERT INTO agent_oom_kills(space_id,kills,killed_at,execution_id)
    VALUES ('space-0',2,1795721037,'agent');
