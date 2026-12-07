-- At core migration 444, which makes the table:
BEGIN;
INSERT INTO journal_bounds(space_id,kind,alerted) VALUES ('busy','agent_state',0);
INSERT INTO journal_bounds(space_id,kind,alerted) VALUES ('heard','item_activity',1);
INSERT INTO journal_bounds(space_id,kind,alerted) VALUES ('chatty','progress_changed',0);
COMMIT;
