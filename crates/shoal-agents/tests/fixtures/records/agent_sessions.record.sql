-- Rows as agents migration 10, which created the table, wrote them.
INSERT INTO spaces(id,record) VALUES ('space','{"name":"space","created_at":0}');
INSERT INTO agent_sessions(execution_id,space_id,record)
    VALUES ('session-0','space','{"reported":"s1"}'),
        ('session-1','space','{"carried":{"converted":true,"moved":true,"session":"s0"}}'),
        ('session-2','space','{"carried":{"copied":{"earlier_files":true,"held_elsewhere":true},"handoff":{"note":"note","told":"Carry on"}}}'),
        ('session-3','space','{"carried":{"copied":{},"handoff":{"told":"Carry on"}}}'),
        ('session-4','space','{}');
