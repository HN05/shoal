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
-- At links migration 5
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','space_items','["plan","related","https://forge.example/team/repo/issues/5"]',0,X'87AA637265617465645F6174CE6553F22CA46B696E64A56973737565A8706F736974696F6E01A872656C6174696F6EA77375626A656374A873706163655F6964A4706C616EA57469746C65A4506C616EA375726CD92868747470733A2F2F666F7267652E6578616D706C652F7465616D2F7265706F2F6973737565732F35');
