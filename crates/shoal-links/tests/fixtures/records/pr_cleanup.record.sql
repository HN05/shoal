-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-0',NULL,1,NULL,NULL,NULL,0,'{"name":"space-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-1',NULL,2,NULL,NULL,NULL,0,'{"name":"space-1","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-2',NULL,3,NULL,NULL,NULL,0,'{"name":"space-2","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-0','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-1','00000000-0000-0000-0000-000000000000');
INSERT INTO space_parents(space_id,parent_id) VALUES ('space-2','00000000-0000-0000-0000-000000000000');
INSERT INTO pr_cleanup(space_id,record) VALUES ('space-0','{"error":"the forge could not be reached","head":null,"merged_head":"0123456789abcdef0123456789abcdef01234567","urls":["https://forge.example/team/repo/pulls/12"]}');
INSERT INTO pr_cleanup(space_id,record) VALUES ('space-1','{"error":null,"head":null,"urls":["https://forge.example/team/repo/pulls/13"]}');
INSERT INTO pr_cleanup(space_id,record) VALUES ('space-2','{"error":null,"head":"0123456789abcdef0123456789abcdef01234567"}');
COMMIT;
