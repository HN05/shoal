-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-0',NULL,1,NULL,NULL,NULL,0,'{"name":"space-0","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-0','00000000-0000-0000-0000-000000000000');
INSERT INTO space_holds(space_id,name,placed_by,record) VALUES ('space-0','a','user','{"created_at":1}');
INSERT INTO space_holds(space_id,name,placed_by,record) VALUES ('space-0','b','agent','{"reason":"Keep the logs","created_at":2}');
COMMIT;
