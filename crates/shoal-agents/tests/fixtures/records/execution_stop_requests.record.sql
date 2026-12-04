-- Rows as agents migration 12, which made the table, wrote them: a stop of
-- each kind of save, within the hand-overs and keeping the agent's place.
INSERT INTO spaces(id,record) VALUES ('space-0','{}');
INSERT INTO executions(id,space_id,state)
    VALUES ('stop-0','space-0','stopping'),
        ('stop-1','space-0','stopping'),
        ('stop-2','space-0','stopping'),
        ('stop-3','space-0','stopping'),
        ('stop-4','space-0','stopping');
INSERT INTO execution_stop_requests(execution_id,record)
    VALUES ('stop-0','{"cause":{"kind":"user_stop"},"save":"everything"}'),
        ('stop-1','{"cause":{"kind":"repair"},"save":"nothing","handovers_held":true}'),
        ('stop-2','{"cause":{"kind":"removal"},"save":"removed_agents"}'),
        ('stop-3','{"cause":{"kind":"daemon_stop"},"save":"shutdown"}'),
        ('stop-4','{"cause":{"kind":"conversion"},"save":"nothing","handovers_held":true,"keeps_place":true}');
