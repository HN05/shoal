-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('work','/work','work','ready','abc','/admin',0,0,'{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work','repo',1,0,'{"name":"work","created_at":0}');
COMMIT;
-- At reviews migration 8, after which a reviewer reviews a series commit by
-- commit; migration 6 dropped the one-shot reviewer's review above:
BEGIN;
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,state,verdict,posted,record) VALUES (1,'work','{"kind":"workspace"}','reviewer','reviewer','claude','pending',NULL,NULL,'{"created_at":1}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,state,verdict,posted,record) VALUES (2,'work','{"kind":"workspace"}','reviewer','reviewer','claude','finished','comment',NULL,'{"created_at":1,"head":"a1b2c3d","base":"f0e1d2c","ended_at":3,"summary":"Two findings"}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,state,verdict,posted,record) VALUES (3,'work','{"kind":"workspace"}','space','parent',NULL,'cancelled',NULL,NULL,'{"created_at":1,"cancelled_by":"work","ended_at":3}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,state,verdict,posted,record) VALUES (4,'work','{"kind":"workspace"}','reviewer','waking','claude','pending',NULL,NULL,'{"created_at":1,"untold":true}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,state,verdict,posted,record) VALUES (5,'work','{"kind":"pr","url":"https://forge.example/team/repo/pulls/12","head":"topic","base":"main","post":true}','reviewer','reviewer','claude','finished','approve','{"posted":"posted","url":"https://forge.example/team/repo/pulls/12#review-3"}','{"created_at":1,"head":"a1b2c3d","base":"f0e1d2c","ended_at":3,"vouched":2}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,state,verdict,posted,record) VALUES (6,'work','{"kind":"workspace"}','reviewer','series','claude','pending',NULL,NULL,'{"created_at":1,"head":"a1b2c3d","base":"f0e1d2c","part":{"series":"c3d4e5f","base":"b0b1b2b","lead":4,"position":2,"count":3,"subject":"Read the series","patch_id":"9f8e7d"}}');
INSERT INTO reviews(id,workspace_id,target,opener,opener_id,agent,state,verdict,posted,record) VALUES (7,'work','{"kind":"pr","url":"https://forge.example/team/repo/pulls/12","head":"topic","base":"main","post":true}','user','00000000-0000-0000-0000-000000000000',NULL,'finished','request_changes','{"posted":"failed","error":"the forge refused the review"}','{"created_at":1,"ended_at":3}');
COMMIT;
-- At reviews migration 11, after which a publication may be under way:
BEGIN;
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','reviews','8',0,X'8DA2696408AC776F726B73706163655F6964A4776F726BA66E756D62657208A674617267657485A46B696E64A27072A375726CD92868747470733A2F2F666F7267652E6578616D706C652F7465616D2F7265706F2F70756C6C732F3132A468656164A5746F706963A462617365A46D61696EA77075626C697368C3A66F70656E6572A475736572A96F70656E65725F6964D92430303030303030302D303030302D303030302D303030302D303030303030303030303030A57374617465A866696E6973686564A776657264696374A7636F6D6D656E74A97075626C697368656482AB7075626C69636174696F6EA773656E64696E67A375726CD92868747470733A2F2F666F7267652E6578616D706C652F7465616D2F7265706F2F70756C6C732F3132AA637265617465645F617401A468656164A761316232633364A462617365A766306531643263A8656E6465645F617403');
COMMIT;
-- At reviews migration 11, after which a review imported from the forge
-- names its author there:
BEGIN;
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','reviews','9',0,X'8DA2696409AC776F726B73706163655F6964A4776F726BA66E756D62657209A674617267657481A46B696E64A9776F726B7370616365A66F70656E6572A5666F726765A96F70656E65725F6964D92430303030303030302D303030302D303030302D303030302D303030303030303030303030A57374617465A866696E6973686564A776657264696374A7617070726F7665AA637265617465645F617401A468656164A761316232633364A462617365A766306531643263A8656E6465645F617403A5666F72676583A56C6F67696EA3616E6EA475736572C3A36B6579B8616E6E20323032362D31322D31365431303A30303A30305A');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','reviews','10',0,X'8EA269640AAC776F726B73706163655F6964A4776F726BA66E756D6265720AA674617267657481A46B696E64A9776F726B7370616365A66F70656E6572A5666F726765A96F70656E65725F6964D92430303030303030302D303030302D303030302D303030302D303030303030303030303030A57374617465A866696E6973686564A776657264696374AF726571756573745F6368616E676573AA637265617465645F617401A468656164A761316232633364A462617365A766306531643263A8656E6465645F617403A773756D6D617279AB54776F20706F696E74732EA5666F72676582A56C6F67696EA3626F62A36B6579B8626F6220323032362D31322D31365431313A30303A30305A');
COMMIT;
-- At reviews migration 11, after which a review records the turn its
-- reviewer stalled after:
BEGIN;
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','reviews','11',0,X'8AA269640BAC776F726B73706163655F6964A4776F726BA66E756D6265720BA674617267657481A46B696E64A9776F726B7370616365A66F70656E6572A87265766965776572A96F70656E65725F6964A77374616C6C6564A56167656E74A6636C61756465A57374617465A770656E64696E67AA637265617465645F617401AC7374616C6C65645F7475726E04');
COMMIT;
