-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO resource_pools(scope,name,definition) VALUES ('global','devices','{}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,setup_finished,setup_skipped,record) VALUES ('work','/work','worker','ready','abc','/admin',0,0,'{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO resource_leases(id,workspace_id,scope,pool,name,mode,acquirer,acquirer_id,record) VALUES ('lease-0','work','global','devices','default','write','user','00000000-0000-0000-0000-000000000000','{"resource":"phone","reason":"Test on a device","created_at":5}');
INSERT INTO resource_leases(id,workspace_id,scope,pool,name,mode,acquirer,acquirer_id,record) VALUES ('lease-1','work','global','devices','ci','permit','agent','work','{"resource":"main-broken","reason":null,"created_at":5}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work','repo',3,0,'{"name":"worker","created_at":0}');
COMMIT;
