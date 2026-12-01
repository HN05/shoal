-- Rows as v0.21.0, the floor, wrote them: the shape they keep.
INSERT INTO spaces(id,kind,name) VALUES ('chat','chat','chat');
INSERT INTO executions(id,space_id,state)
    VALUES ('run-0','chat','running');
INSERT INTO chat_marks(execution_id,alert)
    VALUES ('run-0','{"attachments":[{"path":"/work/report.md","title":"Report"},{"path":"/work/b"}],"recipients":{"kind":"user"},"to":"up"}');
INSERT INTO executions(id,space_id,state)
    VALUES ('run-1','chat','running');
INSERT INTO chat_marks(execution_id,alert)
    VALUES ('run-1','{"recipients":{"kind":"coordinator","space":{"id":"parent","name":"parent","number":2}},"to":"up"}');
INSERT INTO executions(id,space_id,state)
    VALUES ('run-2','chat','running');
INSERT INTO chat_marks(execution_id,alert)
    VALUES ('run-2','{"recipients":{"kind":"above"},"to":"up"}');
INSERT INTO executions(id,space_id,state)
    VALUES ('run-3','chat','running');
INSERT INTO chat_marks(execution_id,alert)
    VALUES ('run-3','{"recipients":{"kind":"space","machine":"laptop","space":{"id":"child","name":"child","number":3}},"to":{"space":{"space":"child"}}}');
INSERT INTO executions(id,space_id,state)
    VALUES ('run-4','chat','running');
INSERT INTO chat_marks(execution_id,alert)
    VALUES ('run-4','{"recipients":{"kind":"space","space":{"id":"child","name":"child","number":3}},"to":{"space":{"space":"child"}}}');
INSERT INTO executions(id,space_id,state)
    VALUES ('run-5','chat','running');
INSERT INTO chat_marks(execution_id,alert)
    VALUES ('run-5','{"recipients":{"kind":"all","repository":"repo"},"to":{"all":{"repository":{"id":"repo"}}}}');
INSERT INTO executions(id,space_id,state)
    VALUES ('run-6','chat','running');
INSERT INTO chat_marks(execution_id,alert)
    VALUES ('run-6','{"recipients":{"kind":"all"},"to":{"all":{"repository":"shoal"}}}');
INSERT INTO executions(id,space_id,state)
    VALUES ('run-7','chat','running');
INSERT INTO chat_marks(execution_id,alert)
    VALUES ('run-7','{"recipients":{"kind":"all"},"to":{"all":{"repository":{"path":"/work/shoal","value":"../shoal"}}}}');
INSERT INTO executions(id,space_id,state)
    VALUES ('run-8','chat','running');
INSERT INTO chat_marks(execution_id,alert)
    VALUES ('run-8','{"recipients":{"kind":"all"},"to":{"all":{}}}');
