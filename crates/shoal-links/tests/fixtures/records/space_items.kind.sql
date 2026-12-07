-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work',NULL,3,NULL,NULL,NULL,0,'{"name":"worker","created_at":0}',NULL);
INSERT INTO space_items(space_id,relation,kind,url) VALUES ('work','opened','issue','https://forge.example/team/repo/issues/2');
INSERT INTO space_items(space_id,relation,kind,url) VALUES ('work','related','ci','https://forge.example/team/repo/actions/runs/3');
INSERT INTO space_items(space_id,relation,kind,url) VALUES ('work','opened','pr','https://forge.example/team/repo/pulls/4');
INSERT INTO space_item_details(space_id,relation,url,record) VALUES ('work','opened','https://forge.example/team/repo/issues/2','{"title":"Follow-up","created_at":1700000000}');
INSERT INTO space_item_details(space_id,relation,url,record) VALUES ('work','related','https://forge.example/team/repo/actions/runs/3','{"title":null,"created_at":1700000100}');
INSERT INTO space_item_details(space_id,relation,url,record) VALUES ('work','opened','https://forge.example/team/repo/pulls/4','{"title":"Fix","created_at":1700000200}');
COMMIT;
