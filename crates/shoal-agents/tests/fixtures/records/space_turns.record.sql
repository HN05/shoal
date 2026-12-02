-- Rows as v0.21.0, the floor, wrote them: a count a state kept, and one
-- only a state recorded, which core migration 400 counts.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0'),('space-1','chat','space-1');
INSERT INTO space_turns(space_id,turn) VALUES ('space-0',3);
INSERT INTO space_agent_state(space_id,state,since,turn) VALUES ('space-1','idle',1795721037,3);
