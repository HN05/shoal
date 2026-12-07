-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-0',NULL,1,NULL,NULL,NULL,0,'{"name":"space-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-1',NULL,2,NULL,NULL,NULL,0,'{"name":"space-1","created_at":0}',NULL);
INSERT INTO space_priority(space_id,priority) VALUES ('space-0',75);
INSERT INTO space_priority(space_id,priority) VALUES ('space-1',0);
COMMIT;
