-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO claims(id) VALUES (7);
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo-0','/repo-0',NULL,0,'{"source":"/repo","last_used":0,"workspaces_dir":"/","shared_url":null}');
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo-1','/repo-1',NULL,0,'{"source":"/repo","last_used":0,"workspaces_dir":"/","shared_url":null}');
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo-2','/repo-2',NULL,0,'{"source":"/repo","last_used":0,"workspaces_dir":"/","shared_url":null}');
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo-3','/repo-3',NULL,0,'{"source":"/repo","last_used":0,"workspaces_dir":"/","shared_url":null}');
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo-4','/repo-4',NULL,0,'{"source":"/repo","last_used":0,"workspaces_dir":"/","shared_url":null}');
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo-5','/repo-5',NULL,0,'{"source":"/repo","last_used":0,"workspaces_dir":"/","shared_url":null}');
INSERT INTO repository_operations(id,subject,kind,state,claim,record,created_at) VALUES (1,'repo-0','move','moving',NULL,'{"source":"/repo-0","destination":"/moved-0","source_id":"1:2","destination_id":"1:3","states":{"failed":"failed","preparing":"preparing","ready":"ready"}}',1796480476);
INSERT INTO repository_operations(id,subject,kind,state,claim,record,created_at) VALUES (2,'repo-1','move','switched',NULL,'{"source":"/repo-1","destination":"/moved-1","source_id":"1:2","destination_id":"1:3","states":{"reconciling":"reconciling","removing":"removing","stopping":"stopping"}}',1796480476);
INSERT INTO repository_operations(id,subject,kind,state,claim,record,created_at) VALUES (3,'repo-2','move','rolling_back',NULL,'{"source":"/repo-2","destination":"/moved-2","source_id":"1:2","destination_id":"1:3","states":{"restoring":"restoring","updating":"updating"}}',1796480476);
INSERT INTO repository_operations(id,subject,kind,state,claim,record,created_at) VALUES (4,'repo-3','move','moving',NULL,'{"source":"/repo-3","destination":"/moved-3","source_id":"1:2","destination_id":"1:3","states":{}}',1796480476);
INSERT INTO repository_operations(id,subject,kind,state,claim,record,created_at) VALUES (5,'repo-4','removal','removing_spaces',NULL,'{"directory_id":"1:2","workspace_paths":["/work/fix","/work/docs"],"unattended":true}',1796480476);
INSERT INTO repository_operations(id,subject,kind,state,claim,record,created_at) VALUES (6,'repo-5','removal','deleting_files',7,'{"workspace_paths":[]}',1796480476);
COMMIT;
