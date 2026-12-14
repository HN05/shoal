-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO removed_space_files(space_id,expires_at) VALUES ('gone',60);
COMMIT;
