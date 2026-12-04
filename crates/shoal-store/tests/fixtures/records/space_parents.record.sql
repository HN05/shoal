-- Rows as v0.21.0, the floor, wrote them: a link without a record, which
-- the migration that added the column gives an empty one.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0');
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-0','parent');
-- Rows as migration 440, which added the column, wrote them: the shape
-- they keep.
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
