-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO agent_queue(seq,id,kind,state) VALUES (1,'entry-0','launch','queued');
INSERT INTO agent_queue(seq,id,kind,state) VALUES (2,'entry-1','launch','queued');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-0','space','space-0');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-0','launch','entry-1');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-0','issue','https://forge.example/o/r/issues/1');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-1','pr','https://forge.example/o/r/pulls/2');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-1','ci_run','https://forge.example/o/r/actions/runs/3');
INSERT INTO agent_queue_blockers(entry_id,kind,target) VALUES ('entry-1','setup','space-1');
COMMIT;
