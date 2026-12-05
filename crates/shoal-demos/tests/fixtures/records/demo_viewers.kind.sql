-- Rows as v0.21.0, the floor, wrote them:
-- the port in a column beside the process.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','work','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name) VALUES ('work','workspace','repo','work');
COMMIT;
INSERT INTO executions(id,space_id,state) VALUES ('run-0','work','running');
INSERT INTO demos(execution_id,workspace_id,name,started_at,record) VALUES ('run-0','work','demo-0',1,'{"id":"launch-0","host":"tmux"}');
INSERT INTO demo_viewers(execution_id,port,process,serving)
    VALUES ('run-0',4000,'{"birth":"Sat Nov 28 10:00:00 2026","pid":123}',1);
INSERT INTO executions(id,space_id,state) VALUES ('run-1','work','running');
INSERT INTO demos(execution_id,workspace_id,name,started_at,record) VALUES ('run-1','work','demo-1',1,'{"id":"launch-1","host":"tmux"}');
INSERT INTO demo_viewers(execution_id,port,process,serving)
    VALUES ('run-1',4001,'{"birth":"Sat Nov 28 10:00:01 2026","pid":456,"unique":{"boot":"b1","id":9}}',0);
