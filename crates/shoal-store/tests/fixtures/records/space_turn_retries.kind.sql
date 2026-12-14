-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES ('waiting','run-0',0);
INSERT INTO space_turn_retries(space_id,execution_id,delivered) VALUES ('delivered','run-1',1);
INSERT INTO spaces(id,disposable,record) VALUES ('waiting',0,'{"name":"waiting","created_at":0}');
INSERT INTO spaces(id,disposable,record) VALUES ('delivered',0,'{"name":"delivered","created_at":0}');
COMMIT;
