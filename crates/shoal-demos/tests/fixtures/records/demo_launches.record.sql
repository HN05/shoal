-- Rows as core migration 421, which created the table, wrote them.
BEGIN;
INSERT INTO spaces(id,record) VALUES ('work','{"name":"work","created_at":0}');
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','work','ready','abc','/admin');
COMMIT;
INSERT INTO executions(id,space_id,state) VALUES ('run-0','work','running');
INSERT INTO demos(execution_id,workspace_id,name,record)
    VALUES ('run-0','work','demo-0','{"preset":"simulator","environment":{"SHOAL_SIM_UDID":"UDID-1"}}');
INSERT INTO demo_launches(execution_id,record)
    VALUES ('run-0','{"id":"launch-0","viewer_command":["serve-sim","{udid}"],"host":"zmx","group":"shoal","place":"app","data":{"socket":"/run/zmx"},"owned":true,"instance":"16435:1795721037","nested":{"host":"herdr","group":"shoal","place":"pane-1","data":{"socket":"/run/herdr"},"owned":true,"instance":"1","nested":{"host":"rex"}},"started_at":1}');
INSERT INTO executions(id,space_id,state) VALUES ('run-1','work','running');
INSERT INTO demos(execution_id,workspace_id,name,record)
    VALUES ('run-1','work','demo-1','{"preset":"web"}');
INSERT INTO demo_launches(execution_id,record)
    VALUES ('run-1','{"id":"launch-1","open":["/"],"scheme":"https","host":"rex","started_at":1}');
INSERT INTO executions(id,space_id,state) VALUES ('run-2','work','running');
INSERT INTO demos(execution_id,workspace_id,name,record)
    VALUES ('run-2','work','demo-2','{"preset":"server"}');
INSERT INTO demo_launches(execution_id,record)
    VALUES ('run-2','{"id":"launch-2","scheme":"http","host":"tmux","started_at":1}');
INSERT INTO executions(id,space_id,state) VALUES ('run-3','work','running');
INSERT INTO demos(execution_id,workspace_id,name,record) VALUES ('run-3','work','demo-3','{}');
INSERT INTO demo_launches(execution_id,record)
    VALUES ('run-3','{"id":"launch-3","host":"zellij","started_at":1}');
INSERT INTO executions(id,space_id,state) VALUES ('run-4','work','running');
INSERT INTO demos(execution_id,workspace_id,name,record) VALUES ('run-4','work','demo-4','{}');
INSERT INTO demo_launches(execution_id,record)
    VALUES ('run-4','{"id":"launch-4","host":"terminal","started_at":1}');
INSERT INTO executions(id,space_id,state) VALUES ('run-5','work','running');
INSERT INTO demos(execution_id,workspace_id,name,record) VALUES ('run-5','work','demo-5','{}');
INSERT INTO demo_launches(execution_id,record)
    VALUES ('run-5','{"id":"launch-5","host":"herdr","started_at":1}');
