-- Rows as v0.21.0, the floor, wrote them: each place keeps its host, ID and
-- instance inside.
INSERT INTO spaces(id,kind,name) VALUES ('work','chat','work');
INSERT INTO executions(id,space_id,state,wrapper,child,group_id,scope_token,origin,agent,
        agent_execution,model,effort,mode,narrowing)
    VALUES ('run-0','work','running','{"birth":"Sat Nov 28 10:00:00 2026","pid":123}',
        '{"birth":"Sat Nov 28 10:00:01 2026","pid":456,"unique":{"boot":"b1","id":9}}',456,
        'token','{"host":"herdr","place":"place-0","instance":"0:1","data":{"bin_dir":"/usr/bin"},"group":"session:01a1","nested":{"data":{"socket":"/run/zmx"},"group":"shoal","host":"zmx","instance":"16435:1795721037","nested":{"host":"herdr"},"owned":true,"place":"chat-b559"},"owned":true}',
        'claude','agent','opus','high','worker','{"any_space":"propose","merge":"gate","push":"propose"}');
INSERT INTO executions(id,space_id,state) VALUES ('run-1','work','running');
INSERT INTO executions(id,space_id,state,wrapper,child,origin)
    VALUES ('run-2','work','running',
        '{"birth":"Sat Nov 28 10:00:01 2026","pid":456,"unique":{"boot":"b1","id":9}}',
        '{"birth":"Sat Nov 28 10:00:00 2026","pid":123}','{"host":"rex","place":"place-1"}');
INSERT INTO executions(id,space_id,state,origin)
    VALUES ('run-3','work','running','{"host":"zmx","place":"place-2","instance":"2:1","nested":{"host":"rex"}}'),
        ('run-4','work','running','{"host":"tmux","place":"place-3","nested":{"host":"tmux"}}'),
        ('run-5','work','running','{"host":"zellij","place":"place-4","nested":{"host":"zellij"}}'),
        ('run-6','work','running','{"host":"terminal","nested":{"host":"terminal"}}');
