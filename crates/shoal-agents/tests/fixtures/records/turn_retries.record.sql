-- Rows as core migration 409, which created the table, wrote them.
INSERT INTO spaces(id,name) VALUES ('space-0','space-0'),('space-1','space-1'),('space-2','space-2'),('space-3','space-3');
INSERT INTO space_turn_retries(space_id,execution_id,delivered)
    VALUES ('space-0','agent-0',0),('space-1','agent-1',1),('space-2','agent-2',0),('space-3','agent-3',0);
INSERT INTO turn_retries(space_id,record)
    VALUES ('space-0','{"failure":"rate_limited","attempt":2,"due_at":1795721037,"resets_at":1795720977}'),
        ('space-1','{"failure":"overloaded","attempt":1,"due_at":1795721037}'),
        ('space-2','{"failure":"server_error","attempt":1,"due_at":1795721037}'),
        ('space-3','{"failure":"other","attempt":1,"due_at":1795721037}');
