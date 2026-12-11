-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO removed_space_files(space_id,expires_at) VALUES ('gone',60);
COMMIT;
