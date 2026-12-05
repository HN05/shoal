-- Rows as v0.21.0, the floor, wrote them: the launch in the demo's record.
-- Each launch repeats the demo's name.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','work','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name) VALUES ('work','workspace','repo','work');
COMMIT;
INSERT INTO executions(id,space_id,state) VALUES ('run-0','work','running');
INSERT INTO demos(execution_id,workspace_id,name,started_at,record)
    VALUES ('run-0','work','demo-0',1,'{"name":"demo-0","id":"launch-0","preset":"simulator","viewer_command":["serve-sim","{udid}"],"environment":{"SHOAL_SIM_UDID":"UDID-1"},"host":"zmx","group":"shoal","place":"app","data":{"socket":"/run/zmx"},"owned":true,"instance":"16435:1795721037","nested":{"host":"herdr","group":"shoal","place":"pane-1","data":{"socket":"/run/herdr"},"owned":true,"instance":"1","nested":{"host":"rex"}}}');
INSERT INTO executions(id,space_id,state) VALUES ('run-1','work','running');
INSERT INTO demos(execution_id,workspace_id,name,started_at,record)
    VALUES ('run-1','work','demo-1',1,'{"name":"demo-1","id":"launch-1","preset":"web","open":["/"],"scheme":"https","host":"rex"}');
INSERT INTO executions(id,space_id,state) VALUES ('run-2','work','running');
INSERT INTO demos(execution_id,workspace_id,name,started_at,record)
    VALUES ('run-2','work','demo-2',1,'{"name":"demo-2","id":"launch-2","preset":"server","scheme":"http","host":"tmux"}');
INSERT INTO executions(id,space_id,state) VALUES ('run-3','work','running');
INSERT INTO demos(execution_id,workspace_id,name,started_at,record)
    VALUES ('run-3','work','demo-3',1,'{"name":"demo-3","id":"launch-3","host":"zellij"}');
INSERT INTO executions(id,space_id,state) VALUES ('run-4','work','running');
INSERT INTO demos(execution_id,workspace_id,name,started_at,record)
    VALUES ('run-4','work','demo-4',1,'{"name":"demo-4","id":"launch-4","host":"terminal"}');
INSERT INTO executions(id,space_id,state) VALUES ('run-5','work','running');
INSERT INTO demos(execution_id,workspace_id,name,started_at,has_run,record)
    VALUES ('run-5','work','demo-5',1,1,'{"name":"demo-5","id":"launch-5","host":"herdr"}');
