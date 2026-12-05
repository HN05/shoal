-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,base_workspace_id,start_commit,made_for,setup_skipped,pending_plan,builds_on,record) VALUES ('work','/work','work','ready','abc',NULL,'/admin',0,NULL,NULL,NULL,0,NULL,NULL,'{}');
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work','repo',1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO demo_starts(launch_id,workspace_id,name,state,error,record) VALUES ('launch-0','work','demo-0','placing',NULL,'{"changed_at":1795721037,"command":["npm","run","dev"],"env":{"SHOAL_ORIGIN":"null","SHOAL_OUTPUT":"text"},"environment":{"PORT":"49200"},"open":["sh","-c","open $PORT"],"place":{"data":{"socket":"/run/zmx"},"group":"shoal","host":"zmx","instance":"16435:1795721037","nested":{"data":{"socket":"/run/herdr"},"group":"shoal","host":"herdr","instance":"1","nested":{"host":"rex"},"owned":true,"place":"pane-1"},"owned":true,"place":"first-site"},"preset":"web","scheme":"https","tells":"agent-space"}');
INSERT INTO demo_starts(launch_id,workspace_id,name,state,error,record) VALUES ('launch-1','work','demo-1','placing',NULL,'{"changed_at":1795721037,"command":["./run"],"environment":{"SHOAL_SIM_UDID":"UDID-1"},"place":{"host":"tmux"},"preset":"simulator","viewer_command":["serve-sim","{udid}"]}');
INSERT INTO demo_starts(launch_id,workspace_id,name,state,error,record) VALUES ('launch-2','work','demo-2','placing',NULL,'{"changed_at":1,"command":["./serve"],"place":{"host":"zellij"},"preset":"server","scheme":"http"}');
INSERT INTO demo_starts(launch_id,workspace_id,name,state,error,record) VALUES ('launch-3','work','demo-3','placing',NULL,'{"changed_at":1,"command":["cargo","run"],"place":{"host":"terminal"}}');
INSERT INTO demo_starts(launch_id,workspace_id,name,state,error,record) VALUES ('launch-4','work','demo-4','placing',NULL,'{"changed_at":1,"command":["cargo","run"],"place":{"host":"herdr"}}');
INSERT INTO demo_starts(launch_id,workspace_id,name,state,error,record) VALUES ('launch-5','work','demo-5','placing',NULL,'{"changed_at":1,"command":["cargo","run"],"place":{"host":"rex"}}');
INSERT INTO demo_starts(launch_id,workspace_id,name,state,error,record) VALUES ('launch-6','work','demo-6','placing',NULL,'{"changed_at":1,"command":["cargo","run"]}');
INSERT INTO demo_starts(launch_id,workspace_id,name,state,error,record) VALUES ('launch-7','work','demo-6','running',NULL,'{"changed_at":2,"command":["cargo","run"]}');
INSERT INTO demo_starts(launch_id,workspace_id,name,state,error,record) VALUES ('launch-8','work','demo-6','failed','no host','{"changed_at":3,"command":["cargo","run"]}');
COMMIT;
