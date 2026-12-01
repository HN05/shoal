-- Rows as v0.21.0, the floor, wrote them:
-- each place keeps its host, ID and instance inside.
INSERT INTO spaces(id,kind,name) VALUES ('work','chat','work');
INSERT INTO executions(id,space_id,state,origin)
    VALUES ('run-0','work','running','{"host":"herdr","place":"place-0","instance":"0:1","data":{"bin_dir":"/usr/bin"},"group":"session:01a1","nested":{"data":{"socket":"/run/zmx"},"group":"shoal","host":"zmx","instance":"16435:1795721037","nested":{"host":"herdr"},"owned":true,"place":"chat-b559"},"owned":true}');
INSERT INTO executions(id,space_id,state,origin)
    VALUES ('run-1','work','running','{"host":"rex","place":"place-1"}');
INSERT INTO executions(id,space_id,state,origin)
    VALUES ('run-2','work','running','{"host":"zmx","place":"place-2","instance":"2:1","nested":{"host":"rex"}}');
INSERT INTO executions(id,space_id,state,origin)
    VALUES ('run-3','work','running','{"host":"tmux","place":"place-3","nested":{"host":"tmux"}}');
INSERT INTO executions(id,space_id,state,origin)
    VALUES ('run-4','work','running','{"host":"zellij","place":"place-4","instance":"4:1","nested":{"host":"zellij"}}');
INSERT INTO executions(id,space_id,state,origin)
    VALUES ('run-5','work','running','{"host":"terminal","place":"place-5","nested":{"host":"terminal"}}');
