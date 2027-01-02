-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-0','space','{"reported":"s1"}');
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-1','space','{"carried":{"converted":true,"moved":true,"session":"s0"}}');
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-2','space','{"carried":{"copied":{"earlier_files":true,"held_elsewhere":true},"handoff":{"note":"note","told":"Carry on"}}}');
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-3','space','{"carried":{"copied":{},"handoff":{"told":"Carry on"}}}');
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-4','space','{}');
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-5','space','{"carried":{"restart":{"fresh":true}}}');
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-6','space','{"carried":{"restart":{"prompt":"Check disk usage"}}}');
INSERT INTO spaces(id,disposable,record) VALUES ('space',0,'{"name":"space","created_at":0}');
COMMIT;
