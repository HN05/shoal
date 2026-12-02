-- Rows of agents migration 2, which created the saved agents.
INSERT INTO spaces(id,name) VALUES ('space','space');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','stopped','stopped','{"agent":"claude","stopped_at":1700000000}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','unreadable','last_session','{}');
