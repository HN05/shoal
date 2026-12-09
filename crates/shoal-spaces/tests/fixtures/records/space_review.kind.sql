-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work',NULL,1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('chat',NULL,2,NULL,NULL,NULL,0,'{"name":"chat","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('chat','00000000-0000-0000-0000-000000000000');
INSERT INTO space_review(space_id,url,kind,record) VALUES ('work','',NULL,'{"created_at":1}');
INSERT INTO space_review(space_id,url,kind,record) VALUES ('work','https://forge.example/o/r/pulls/1','pr','{"created_at":2}');
INSERT INTO space_review(space_id,url,kind,record) VALUES ('chat','https://forge.example/o/r/issues/2','issue','{"created_at":3}');
COMMIT;
