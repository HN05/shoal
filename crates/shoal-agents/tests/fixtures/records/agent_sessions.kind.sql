-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space',NULL,NULL,NULL,NULL,NULL,0,'{"name":"space","created_at":0}',NULL);
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-0','space','{"reported":"s1"}');
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-1','space','{"carried":{"converted":true,"moved":true,"session":"s0"}}');
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-2','space','{"carried":{"copied":{"earlier_files":true,"held_elsewhere":true},"handoff":{"note":"note","told":"Carry on"}}}');
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-3','space','{"carried":{"copied":{},"handoff":{"told":"Carry on"}}}');
INSERT INTO agent_sessions(execution_id,space_id,record) VALUES ('session-4','space','{}');
COMMIT;
