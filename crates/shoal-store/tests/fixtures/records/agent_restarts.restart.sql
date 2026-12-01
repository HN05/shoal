-- Rows as v0.21.0, the floor, wrote them:
-- restarts in the shape they have now.
INSERT INTO spaces(id,kind,name)
    VALUES ('space-0','chat','space-0'),
        ('space-1','chat','space-1'),
        ('space-2','chat','space-2'),
        ('space-3','chat','space-3'),
        ('space-4','chat','space-4'),
        ('space-5','chat','space-5'),
        ('space-6','chat','space-6'),
        ('space-7','chat','space-7');
INSERT INTO agent_restarts(space_id,restart,recorded_at,generation,execution)
    VALUES ('space-0','{"change":{"dropped":["issue_open","pr_open","issue_other_repositories","merge","push","api_writes","daemon","admin","limits","user_holds","notifications","decide","ci_approve","pr_review","triggers"]},"in_place":true,"sequential":true,"wait":true}',1,'generation-0','run-0');
INSERT INTO agent_restarts(space_id,restart,recorded_at,generation,execution)
    VALUES ('space-1','{"change":{"set":{"admin":"deny","api_writes":"direct","ci_approve":"propose","daemon":"deny","decide":"deny","issue_open":"direct","issue_other_repositories":"deny","limits":"direct","merge":"gate","notifications":"direct","pr_open":"propose","pr_review":"propose","push":"deny","triggers":"deny","user_holds":"propose"}}}',1,'generation-1','run-1');
INSERT INTO agent_restarts(space_id,restart,recorded_at,generation,execution)
    VALUES ('space-2','{"change":{"set":{"admin":"direct","decide":"direct","issue_open":"gate","issue_other_repositories":"gate","merge":"propose","push":"gate"}}}',1,'generation-2','run-2');
INSERT INTO agent_restarts(space_id,restart,recorded_at,generation,execution)
    VALUES ('space-3','{"change":{"set":{"issue_other_repositories":"direct","pr_open":"direct","push":"direct"}}}',1,'generation-3','run-3');
INSERT INTO agent_restarts(space_id,restart,recorded_at,generation,execution)
    VALUES ('space-4','{"change":{"set":{"issue_other_repositories":"propose","push":"propose"}}}',1,'generation-4','run-4');
INSERT INTO agent_restarts(space_id,restart,recorded_at,generation,execution)
    VALUES ('space-5','{"change":{"set":{"pr_open":"gate"}}}',1,'generation-5','run-5');
INSERT INTO agent_restarts(space_id,restart,recorded_at,generation,execution)
    VALUES ('space-6','{"change":{}}',1,'generation-6','run-6');
INSERT INTO agent_restarts(space_id,restart,recorded_at,generation,execution)
    VALUES ('space-7','{}',1,'generation-7','run-7');
