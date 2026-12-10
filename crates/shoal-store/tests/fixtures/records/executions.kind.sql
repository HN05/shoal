-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work',NULL,1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-0','work','running','{"agent":"claude","child":{"birth":"Sat Nov 28 10:00:01 2026","pid":456,"unique":{"boot":"b1","id":9}},"effort":"high","group_id":456,"mode":"worker","model":"opus","narrowing":{"control_any_space":"propose","merge":"gate","push":"propose"},"origin":{"data":{"bin_dir":"/usr/bin"},"group":"session:01a1","host":"herdr","instance":"0:1","nested":{"data":{"socket":"/run/zmx"},"group":"shoal","host":"zmx","instance":"16435:1795721037","nested":{"host":"herdr"},"owned":true,"place":"chat-b559"},"owned":true,"place":"place-0"},"wrapper":{"birth":"Sat Nov 28 10:00:00 2026","pid":123}}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-1','work','stopping','{}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-2','work','finished','{"wrapper":{"birth":"Sat Nov 28 10:00:01 2026","pid":456,"unique":{"boot":"b1","id":9}},"child":{"birth":"Sat Nov 28 10:00:00 2026","pid":123},"origin":{"host":"rex","place":"place-1"}}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-3','work','stopping_survivors','{"origin":{"nested":{"host":"rex"},"host":"zmx","place":"place-2","instance":"2:1"}}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-4','work','verifying','{"origin":{"nested":{"host":"tmux"},"host":"tmux","place":"place-3"}}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-5','work','unknown','{"origin":{"nested":{"host":"zellij"},"host":"zellij","place":"place-4"}}');
INSERT INTO executions(id,space_id,state,record) VALUES ('run-6','work','running','{"origin":{"nested":{"host":"terminal"},"host":"terminal"}}');
COMMIT;
