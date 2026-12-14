-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO access_requests(id,repository_id,proposer_id,target_key,name,status,decider,record,active,number,space_number) VALUES ('request-1','repo','gone','pr_open','pr','pending','00000000-0000-0000-0000-000000000000','{}',1,1,7);
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO space_number_holds(request_id,repository_id,number) VALUES ('request-1','repo',7);
COMMIT;
