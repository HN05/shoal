-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','worker','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',3,NULL,NULL,NULL,0,'{"name":"worker","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO resource_pools(scope,name,definition) VALUES ('global','devices','{"capacity":2,"reason":null,"resources":{}}');
INSERT INTO resource_pools(scope,name,definition) VALUES ('repo/repo','checkouts','{"capacity":1,"reason":null,"resources":{}}');
INSERT INTO resource_leases(id,workspace_id,scope,pool,name,mode,acquirer,acquirer_id,record) VALUES ('lease-0','work','global','devices','default','write','user','00000000-0000-0000-0000-000000000000','{"resource":"phone","reason":"Test on a device","created_at":5}');
INSERT INTO resource_leases(id,workspace_id,scope,pool,name,mode,acquirer,acquirer_id,record) VALUES ('lease-1','work','global','devices','ci','permit','agent','work','{"resource":"tablet","reason":null,"created_at":5}');
INSERT INTO resource_leases(id,workspace_id,scope,pool,name,mode,acquirer,acquirer_id,record) VALUES ('lease-2','work','repo/repo','checkouts','default','permit','demo','run-0','{"resource":"app","reason":null,"created_at":5}');
INSERT INTO resource_leases(id,workspace_id,scope,pool,name,mode,acquirer,acquirer_id,record) VALUES ('lease-3','work','global','devices','reader','read','user','00000000-0000-0000-0000-000000000000','{"resource":"phone","reason":null,"created_at":6}');
INSERT INTO repository_resource_leases(lease_id,repository_id,record) VALUES ('lease-2','repo','{"path":"/checkouts/app"}');
COMMIT;
