-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,setup_skipped,record) VALUES ('work','/work/0','topic','ready','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','refs/heads/main','/git/0',1,0,'{"labels":["ios"]}');
INSERT INTO workspaces(id,path,state,base_commit,git_dir,setup_finished,start_commit,made_for,setup_skipped,record) VALUES ('pinned','/work/1','failed','bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb','/git/1',0,'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb','{"ref":"v1"}',0,'{"error":"setup failed","lifecycle_generation":2}');
INSERT INTO workspaces(id,path,state,base_commit,git_dir,setup_finished,start_commit,made_for,setup_skipped,record) VALUES ('review','/work/2','ready','cccccccccccccccccccccccccccccccccccccccc','/git/2',0,'cccccccccccccccccccccccccccccccccccccccc','{"pr":7}',1,'{}');
INSERT INTO workspaces(id,path,branch,state,setup_finished,setup_skipped,pending_plan,record) VALUES ('new','/work/3','fresh','preparing',0,0,'{"source":{"base":"main","branch":{"name":"fresh","remote":"origin"},"kind":"existing"}}','{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,base_workspace_id,setup_skipped,builds_on,record) VALUES ('stacked','/work/4','next','ready','dddddddddddddddddddddddddddddddddddddddd','/git/4',0,'work',0,12,'{"observed_branch":"next","active_at":9}');
INSERT INTO workspaces(id,path,state,base_commit,git_dir,setup_finished,start_commit,setup_skipped,pending_plan,record) VALUES ('planned','/work/5','preparing','dddddddddddddddddddddddddddddddddddddddd','/git/5',0,'dddddddddddddddddddddddddddddddddddddddd',0,'{"source":{"base":"main","branch":{"name":"fresh","remote":"origin"},"kind":"existing"}}','{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('copy','/work/6','copy','stopping','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','/git/6',0,0,'{"copy":{"from":"work","checkpoint":2,"starting_checkpoint":1,"index":"eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"}}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('gone','/work/7','gone','removing','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','/git/7',0,0,'{"removal_directory":"1:2","copy":{"from":"work","starting_checkpoint":3}}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('checked','/work/8','checked','reconciling','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','/git/8',0,0,'{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('restored','/work/9','restored','restoring','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','/git/9',0,0,'{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('updated','/work/10','updated','updating','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','/git/10',0,0,'{}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work','repo',1,0,'{"name":"Fix login","mode":"worker","created_at":1}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('pinned','repo',2,0,'{"name":"v1","created_at":2}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('review','repo',3,0,'{"name":"PR 7","created_at":3}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('new','repo',4,0,'{"name":"fresh","created_at":4}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('stacked','repo',5,0,'{"name":"next","created_at":5}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('planned','repo',6,0,'{"name":"planned","created_at":6}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('copy','repo',7,0,'{"name":"copy","created_at":7}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('gone','repo',8,0,'{"name":"gone","created_at":8}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('checked','repo',9,0,'{"name":"checked","created_at":9}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('restored','repo',10,0,'{"name":"restored","created_at":10}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('updated','repo',11,0,'{"name":"updated","created_at":11}');
COMMIT;
-- At core migration 492, from which a restack records the merged base's
-- head, as a log entry the store appends: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','workspaces','restacked',0,X'87A26964A97265737461636B6564AD7265706F7369746F72795F6964A47265706FA470617468A82F776F726B2F3131AF776F726B747265655F6E756D6265720CA57374617465A57265616479A46865616481A66272616E6368A97265737461636B6564A8636865636B6F757481A76372656174656482A46261736583A6636F6D6D6974D92861616161616161616161616161616161616161616161616161616161616161616161616161616161A97265666572656E6365B8726566732F72656D6F7465732F6F726967696E2F6D61696EAB6D65726765645F68656164D92862626262626262626262626262626262626262626262626262626262626262626262626262626262A76769745F646972A72F6769742F3131');
-- At core migration 494, from which a hold records the state an interruption
-- returns the worktree to, as a log entry the store appends:
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','workspaces','kept',0,X'89A26964A46B657074AD7265706F7369746F72795F6964A47265706FA470617468A82F776F726B2F3132AF776F726B747265655F6E756D6265720DA57374617465A873746F7070696E67A46865616481A66272616E6368A46B657074A8636865636B6F757481A76372656174656482A46261736581A6636F6D6D6974D92861616161616161616161616161616161616161616161616161616161616161616161616161616161A76769745F646972A72F6769742F3132B46C6966656379636C655F67656E65726174696F6E01AA72657475726E735F746FA57265616479');
