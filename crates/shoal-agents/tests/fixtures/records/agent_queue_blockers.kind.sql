-- Rows as v0.26.1, the floor, wrote them: one blocker of each kind, on two
-- entries, in the order they were recorded.
BEGIN;
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (1,'entry-0','launch',NULL,NULL,'queued',NULL,NULL,NULL,NULL);
INSERT INTO agent_queue(seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id) VALUES (2,'entry-1','launch',NULL,NULL,'queued',NULL,NULL,NULL,NULL);
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-0','space','space-0');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-0','launch','entry-1');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-0','issue','https://forge.example/o/r/issues/1');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-1','pr','https://forge.example/o/r/pulls/2');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-1','ci_run','https://forge.example/o/r/actions/runs/3');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-1','setup','space-1');
COMMIT;
