-- Rows of agents migration 2, which created the saved agents.
INSERT INTO spaces(id,record) VALUES ('space','{"name":"space","created_at":0}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','stopped','stopped','{"agent":"claude","stopped_at":1700000000}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','unreadable','last_session','{}');
