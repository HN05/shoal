-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-0',NULL,NULL,NULL,NULL,NULL,0,'{"name":"space-0","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-1',NULL,NULL,NULL,NULL,NULL,0,'{"name":"space-1","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-2',NULL,NULL,NULL,NULL,NULL,0,'{"name":"space-2","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-3',NULL,NULL,NULL,NULL,NULL,0,'{"name":"space-3","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-4',NULL,NULL,NULL,NULL,NULL,0,'{"name":"space-4","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-5',NULL,NULL,NULL,NULL,NULL,0,'{"name":"space-5","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-6',NULL,NULL,NULL,NULL,NULL,0,'{"name":"space-6","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-7',NULL,NULL,NULL,NULL,NULL,0,'{"name":"space-7","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('space-8',NULL,NULL,NULL,NULL,NULL,0,'{"name":"space-8","created_at":0}',NULL);
INSERT INTO claims(id) VALUES (7);
INSERT INTO agent_operations(id,subject,kind,state,claim,record,created_at) VALUES (1,'space-0','restart','begun',7,'{"execution":"run-0","restart":{"change":{"dropped":["issue_open","pr_open","issue_other_repositories","merge","push","api_writes","daemon","admin","limits","user_holds","notifications","decide","ci_approve","pr_review","triggers","skills","read_any_space","control_any_space","agent_tool_calls"]},"in_place":true,"sequential":true,"wait":true}}',1796480545);
INSERT INTO agent_operations(id,subject,kind,state,claim,record,created_at) VALUES (2,'space-1','restart','waiting',NULL,'{"execution":"run-1","restart":{"change":{"set":{"admin":"deny","agent_tool_calls":"gate","api_writes":"direct","ci_approve":"propose","control_any_space":"propose","skills":"propose","daemon":"deny","decide":"deny","issue_open":"direct","issue_other_repositories":"deny","limits":"direct","merge":"gate","notifications":"direct","pr_open":"propose","pr_review":"propose","push":"deny","read_any_space":"deny","triggers":"deny","user_holds":"propose"}}}}',1796480545);
INSERT INTO agent_operations(id,subject,kind,state,claim,record,created_at) VALUES (3,'space-2','restart','waiting',NULL,'{"execution":"run-2","restart":{"change":{"set":{"admin":"direct","agent_tool_calls":"propose","decide":"direct","issue_open":"gate","issue_other_repositories":"gate","merge":"propose","push":"gate"}}}}',1796480545);
INSERT INTO agent_operations(id,subject,kind,state,claim,record,created_at) VALUES (4,'space-3','restart','waiting',NULL,'{"execution":"run-3","restart":{"change":{"set":{"agent_tool_calls":"direct","issue_other_repositories":"direct","pr_open":"direct","push":"direct"}}}}',1796480545);
INSERT INTO agent_operations(id,subject,kind,state,claim,record,created_at) VALUES (5,'space-4','restart','waiting',NULL,'{"execution":"run-4","restart":{"change":{"set":{"issue_other_repositories":"propose","push":"propose"}}}}',1796480545);
INSERT INTO agent_operations(id,subject,kind,state,claim,record,created_at) VALUES (6,'space-5','restart','waiting',NULL,'{"execution":"run-5","restart":{"change":{"set":{"agent_tool_calls":"deny","merge":"deny","pr_open":"gate"}}}}',1796480545);
INSERT INTO agent_operations(id,subject,kind,state,claim,record,created_at) VALUES (7,'space-6','restart','waiting',NULL,'{"execution":"run-6","restart":{"change":{}}}',1796480545);
INSERT INTO agent_operations(id,subject,kind,state,claim,record,created_at) VALUES (8,'space-7','restart','waiting',NULL,'{"execution":"run-7","restart":{}}',1796480545);
INSERT INTO agent_operations(id,subject,kind,state,claim,record,created_at) VALUES (9,'space-8','restart','waiting',NULL,'{"asked_by":"asker","execution":"run-asked","restart":{}}',1796480545);
COMMIT;
-- At agents migration 12, from which a restart records its steps: one that
-- waits for the stopped agent's processes, and ones a new wrapper starts.
INSERT INTO spaces(id,record)
    VALUES ('space-9','{"name":"space-9","created_at":0}'), ('space-10','{"name":"space-10","created_at":0}'), ('space-11','{"name":"space-11","created_at":0}');
INSERT INTO agent_operations(subject,kind,state,record,created_at)
    VALUES ('space-9','restart','begun','{"attempt":2,"execution":"run-waits","restart":{},"waits":"PID 7 survives"}',1796480545);
INSERT INTO agent_operations(subject,kind,state,record,created_at)
    VALUES ('space-10','restart','renewing','{"execution":"run-handed","renewal":{"agent":"claude"},"restart":{}}',1796480545);
INSERT INTO agent_operations(subject,kind,state,record,created_at)
    VALUES ('space-11','restart','renewing','{"execution":"run-renewed","renewal":{"agent":"codex","earlier":["run-first"],"entry":"entry-1"},"restart":{}}',1796480545);
