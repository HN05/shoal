-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('work','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('chat','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-0','work','running','{"agent":"claude","child":{"birth":"Sat Nov 28 10:00:01 2026","pid":456,"unique":{"boot":"b1","id":9}},"effort":"high","group_id":456,"mode":"worker","model":"opus","narrowing":{"control_any_space":"propose","merge":"gate","push":"propose"},"origin":{"data":{"bin_dir":"/usr/bin"},"group":"session:01a1","host":"herdr","instance":"0:1","nested":{"data":{"socket":"/run/zmx"},"group":"shoal","host":"zmx","instance":"16435:1795721037","nested":{"host":"herdr"},"owned":true,"place":"chat-b559"},"owned":true,"place":"place-0"},"wrapper":{"birth":"Sat Nov 28 10:00:00 2026","pid":123}}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-1','work','stopping','{"shoal_run":true}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-2','work','finished','{"wrapper":{"birth":"Sat Nov 28 10:00:01 2026","pid":456,"unique":{"boot":"b1","id":9}},"child":{"birth":"Sat Nov 28 10:00:00 2026","pid":123},"origin":{"host":"rex","place":"place-1"}}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-3','work','stopping_survivors','{"origin":{"nested":{"host":"rex"},"host":"zmx","place":"place-2","instance":"2:1"}}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-4','work','verifying','{"origin":{"nested":{"host":"tmux"},"host":"tmux","place":"place-3"}}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-5','work','unknown','{"origin":{"nested":{"host":"zellij"},"host":"zellij","place":"place-4"}}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-6','chat','running','{"origin":{"nested":{"host":"terminal"},"host":"terminal"}}');
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','repositories','repo',0,X'87A26964A47265706FA66E756D62657201A470617468A52F7265706FA6736F75726365A52F7265706FA96C6173745F7573656401AE776F726B7370616365735F646972A12FA57374617465AA72656769737465726564');
INSERT INTO repositories(id,number,path,contribution,record) VALUES ('repo',1,'/repo',0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO spaces(id,repository_id,number,disposable,record) VALUES ('work','repo',1,0,'{"name":"work","created_at":0}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('chat',2,0,'{"name":"chat","created_at":0}');
INSERT INTO workspaces(id,path,branch,state,base_commit,base_ref,git_dir,setup_finished,setup_skipped,record) VALUES ('work','/work/0','topic','ready','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','refs/heads/main','/git/0',1,0,'{}');
COMMIT;
