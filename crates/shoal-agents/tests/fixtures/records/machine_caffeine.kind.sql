-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO machine_caffeine(id,level,record) VALUES (1,'on','{"since":1795721037}');
COMMIT;
-- In another database:
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO machine_caffeine(id,level,record) VALUES (1,'finish','{"since":1795721037,"until":1795724637}');
COMMIT;
-- In another database:
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO machine_caffeine(id,level,record) VALUES (1,'handover','{"since":1795721037}');
COMMIT;
-- In another database:
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO machine_caffeine(id,level,record) VALUES (1,'off','{"since":1795721037}');
COMMIT;
