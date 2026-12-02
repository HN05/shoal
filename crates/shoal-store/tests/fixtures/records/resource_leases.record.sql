-- Rows as v0.21.0, the floor, wrote them: the member, reason and time in
-- columns.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO resource_pools(scope,name,definition) VALUES ('global','devices','{}');
INSERT INTO resource_leases(id,workspace_id,scope,pool,name,resource,reason,created_at,mode,acquirer,acquirer_id)
    VALUES ('lease-0','work','global','devices','default','phone','Test on a device',5,'write','user',NULL);
INSERT INTO resource_leases(id,workspace_id,scope,pool,name,resource,reason,created_at,mode,acquirer,acquirer_id)
    VALUES ('lease-1','work','global','devices','ci','main-broken',NULL,5,'permit','agent','work');
