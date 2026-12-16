-- Rows as v0.27.4, the floor, wrote them. Baselines came without a
-- migration, so their records sit beside the workspace they belong to.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('work','/work','work','ready','abc','/admin',0,0,'{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work','repo',1,0,'{"name":"work","created_at":0}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','forge_review_baselines','["work","https://forge.example/team/repo/pulls/12"]',0,X'83AC776F726B73706163655F6964A4776F726BA470756C6CD92868747470733A2F2F666F7267652E6578616D706C652F7465616D2F7265706F2F70756C6C732F3132A46B65797391B8626F7420323032362D31322D31365431303A30303A30305A');
COMMIT;
