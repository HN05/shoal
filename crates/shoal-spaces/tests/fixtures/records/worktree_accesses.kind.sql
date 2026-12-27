-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('work','/work/0','topic-0','preparing','cccccccccccccccccccccccccccccccccccccccc','/git/0',0,0,'{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('chat','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','space_reads','["chat","work"]','chat',0,X'82A7726561645F6964A4776F726BA97265616465725F6964A463686174');
INSERT INTO space_reads(reader_id,read_id) VALUES ('chat','work');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work','repo',1,0,'{"name":"work","created_at":0}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('chat','repo',2,0,'{"name":"chat","created_at":0}');
COMMIT;
-- At spaces migration 49, whose holds record the reason they were given:
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (2,'state','worktree_accesses','["review","work"]','review',0,X'84A873706163655F6964A6726576696577AB776F726B747265655F6964A4776F726BA6616363657373A472656164A4686F6C6481A6726561736F6EAA72657669657773206974');
-- Holds on spaces, of which the user's becomes a hold on the worktree.
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','space_holds','["space-0","a"]','space-0',0,X'84AA637265617465645F617401A46E616D65A161A9706C616365645F6279A475736572A873706163655F6964A773706163652D30');
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','space_holds','["space-0","b"]','space-0',0,X'85AA637265617465645F617402A46E616D65A162A9706C616365645F6279A56167656E74A6726561736F6EAD4B65657020746865206C6F6773A873706163655F6964A773706163652D30');
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','space_holds','["work","demo"]','work',0,X'84AA637265617465645F617401A46E616D65A464656D6FA9706C616365645F6279A475736572A873706163655F6964A4776F726B');
