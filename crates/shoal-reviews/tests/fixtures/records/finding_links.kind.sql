-- Rows as v0.27.4, the floor, wrote them. Links came without a migration,
-- so their records sit beside the review they link, sample 5 of reviews.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('work','/work','work','ready','abc','/admin',0,0,'{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work','repo',1,0,'{"name":"work","created_at":0}');
COMMIT;
-- At reviews migration 8, whose table holds the review:
BEGIN;
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,state,verdict,posted,record) VALUES (5,'work','{"kind":"pr","url":"https://forge.example/team/repo/pulls/12","head":"topic","base":"main","post":true}','reviewer','reviewer','claude','finished','approve','{"posted":"posted","url":"https://forge.example/team/repo/pulls/12#review-3"}','{"created_at":1,"head":"a1b2c3d","base":"f0e1d2c","ended_at":3,"vouched":2}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','finding_links','4',0,X'86A674687265616404A672657669657705AC776F726B73706163655F6964A4776F726BA470756C6CD92868747470733A2F2F666F7267652E6578616D706C652F7465616D2F7265706F2F70756C6C732F3132A5666F72676584A57374617465A770656E64696E67A470617468A87372632F612E7273A46C696E6507A4626F6479B52A2A4E69742A2A20E280942052656E616D65206974A7636172726965649101');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','finding_links','6',0,X'88A674687265616406A672657669657705AC776F726B73706163655F6964A4776F726BA470756C6CD92868747470733A2F2F666F7267652E6578616D706C652F7465616D2F7265706F2F70756C6C732F3132A5666F72676582A57374617465A5666F756E64A7636F6D6D656E7421A76361727269656493010204A8696D706F727465649122A87265736F6C766564C3');
COMMIT;
