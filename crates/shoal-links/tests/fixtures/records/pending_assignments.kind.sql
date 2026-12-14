BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work',NULL,1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
COMMIT;
-- At links migration 6
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','pending_assignments','["work","https://forge.example/team/repo/pulls/12"]','work',0,X'82A873706163655F6964A4776F726BA46974656DD92868747470733A2F2F666F7267652E6578616D706C652F7465616D2F7265706F2F70756C6C732F3132');
