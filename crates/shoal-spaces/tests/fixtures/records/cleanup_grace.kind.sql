-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-0',NULL,1,NULL,NULL,NULL,0,'{"name":"space-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-1',NULL,2,NULL,NULL,NULL,0,'{"name":"space-1","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-0','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-1','00000000-0000-0000-0000-000000000000');
INSERT INTO cleanup_grace(space_id,claimed,record) VALUES ('space-0',1,'{"cleanup_at":1}');
INSERT INTO cleanup_grace(space_id,claimed,record) VALUES ('space-1',0,'{"cleanup_at":2}');
COMMIT;
