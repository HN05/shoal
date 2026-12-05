-- Rows as agents migration 8, which made the table, wrote them: restarts
-- the user or a space asked for, waiting or begun.
INSERT INTO spaces(id,record)
    VALUES ('space-0','{}'),
        ('space-1','{}'),
        ('space-2','{}'),
        ('space-3','{}'),
        ('space-4','{}'),
        ('space-5','{}'),
        ('space-6','{}'),
        ('space-7','{}'),
        ('space-8','{}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-0','restart','begun','{"execution":"run-0","restart":{"change":{"dropped":["issue_open","pr_open","issue_other_repositories","merge","push","api_writes","daemon","admin","limits","user_holds","notifications","decide","ci_approve","pr_review","triggers","any_space"]},"in_place":true,"sequential":true,"wait":true}}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-1','restart','waiting','{"execution":"run-1","restart":{"change":{"set":{"admin":"deny","any_space":"propose","api_writes":"direct","ci_approve":"propose","daemon":"deny","decide":"deny","issue_open":"direct","issue_other_repositories":"deny","limits":"direct","merge":"gate","notifications":"direct","pr_open":"propose","pr_review":"propose","push":"deny","triggers":"deny","user_holds":"propose"}}}}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-2','restart','waiting','{"execution":"run-2","restart":{"change":{"set":{"admin":"direct","decide":"direct","issue_open":"gate","issue_other_repositories":"gate","merge":"propose","push":"gate"}}}}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-3','restart','waiting','{"execution":"run-3","restart":{"change":{"set":{"issue_other_repositories":"direct","pr_open":"direct","push":"direct"}}}}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-4','restart','waiting','{"execution":"run-4","restart":{"change":{"set":{"issue_other_repositories":"propose","push":"propose"}}}}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-5','restart','waiting','{"execution":"run-5","restart":{"change":{"set":{"merge":"deny","pr_open":"gate"}}}}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-6','restart','waiting','{"execution":"run-6","restart":{"change":{}}}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-7','restart','waiting','{"execution":"run-7","restart":{}}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-8','restart','waiting','{"asked_by":"asker","execution":"run-asked","restart":{}}');
-- At agents migration 12, from which a restart records its steps: one that
-- waits for the stopped agent's processes, and ones a new wrapper starts.
INSERT INTO spaces(id,record)
    VALUES ('space-9','{}'), ('space-10','{}'), ('space-11','{}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-9','restart','begun','{"attempt":2,"execution":"run-waits","restart":{},"waits":"PID 7 survives"}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-10','restart','renewing','{"execution":"run-handed","renewal":{"agent":"claude"},"restart":{}}');
INSERT INTO agent_operations(subject,kind,state,record)
    VALUES ('space-11','restart','renewing','{"execution":"run-renewed","renewal":{"agent":"codex","earlier":["run-first"],"entry":"entry-1"},"restart":{}}');
