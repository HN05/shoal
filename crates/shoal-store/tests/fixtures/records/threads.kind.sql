-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO threads(id,space_number,number) VALUES (1,3,1);
INSERT INTO threads(id,number) VALUES (2,2);
COMMIT;
