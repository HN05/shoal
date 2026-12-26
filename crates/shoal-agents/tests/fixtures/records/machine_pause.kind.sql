-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO machine_pause(id,record) VALUES (1,'{"paused_at":1795721037}');
COMMIT;
-- In another database:
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO machine_pause(id,record) VALUES (1,'{"paused_at":1795721037,"stopping":true}');
COMMIT;
