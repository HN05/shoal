-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-0','parent','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-1','away','{"elsewhere":{"name":"Plan the release"}}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-2','away','{"elsewhere":{"name":"Fix login","worktree":{"branch":"fix-login"}}}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-3','away','{"elsewhere":{"name":"Review a commit","worktree":{}}}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-4','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-0',1,0,'{"name":"space-0","created_at":0}');
INSERT INTO spaces(id,disposable,record) VALUES ('space-1',0,'{"name":"space-1","created_at":0}');
INSERT INTO spaces(id,disposable,record) VALUES ('space-2',0,'{"name":"space-2","created_at":0}');
INSERT INTO spaces(id,disposable,record) VALUES ('space-3',0,'{"name":"space-3","created_at":0}');
INSERT INTO spaces(id,disposable,record) VALUES ('space-4',0,'{"name":"space-4","created_at":0}');
COMMIT;
