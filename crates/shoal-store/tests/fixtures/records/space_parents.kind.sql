-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-0',NULL,1,NULL,NULL,NULL,0,'{"name":"space-0","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-0','parent');
COMMIT;
-- At core migration 440
INSERT INTO spaces(id,record) VALUES ('space-1','{"name":"space-1","created_at":0}');
INSERT INTO space_parents(space_id,parent_id,record)
    VALUES ('space-1','away','{"elsewhere":{"name":"Plan the release"}}');
INSERT INTO spaces(id,record) VALUES ('space-2','{"name":"space-2","created_at":0}');
INSERT INTO space_parents(space_id,parent_id,record)
    VALUES ('space-2','away','{"elsewhere":{"name":"Fix login","worktree":{"branch":"fix-login"}}}');
INSERT INTO spaces(id,record) VALUES ('space-3','{"name":"space-3","created_at":0}');
INSERT INTO space_parents(space_id,parent_id,record)
    VALUES ('space-3','away','{"elsewhere":{"name":"Review a commit","worktree":{}}}');
-- A top-level space's link below space 0 moves into no record.
INSERT INTO spaces(id,record) VALUES ('space-4','{"name":"space-4","created_at":0}');
INSERT INTO space_parents(space_id,parent_id)
    VALUES ('space-4','00000000-0000-0000-0000-000000000000');
