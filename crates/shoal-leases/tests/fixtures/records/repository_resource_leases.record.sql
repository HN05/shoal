-- Rows as v0.21.0, the floor, wrote them: the checkout's path in a column.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO resource_pools(scope,name,definition) VALUES ('global','checkouts','{}');
INSERT INTO resource_leases(id,workspace_id,scope,pool,name,resource,created_at,mode,acquirer,acquirer_id)
    VALUES ('lease-0','work','global','checkouts','default','app',5,'permit','user',NULL);
INSERT INTO repository_resource_leases(lease_id,repository_id,path) VALUES ('lease-0','repo','/checkouts/app');
