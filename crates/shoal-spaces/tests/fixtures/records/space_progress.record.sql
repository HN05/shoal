-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-0',NULL,1,NULL,NULL,NULL,0,'{"name":"space-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-1',NULL,2,NULL,NULL,NULL,0,'{"name":"space-1","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-0','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-1','00000000-0000-0000-0000-000000000000');
INSERT INTO space_progress(space_id,record,published) VALUES ('space-0','{"status":"Reproduced","steps":[{"key":"1","name":"Read","state":"done"},{"name":"Fix","state":"active"},{"name":"Test","state":"pending"}],"updated_at":1}',0);
INSERT INTO space_progress(space_id,record,published) VALUES ('space-1','{"updated_at":1}',0);
COMMIT;
