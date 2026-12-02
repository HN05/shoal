-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0'),('space-1','chat','space-1');
INSERT INTO space_wake_timers(space_id,due_at,message)
    VALUES ('space-0',1795721037,'Check whether CI finished'),('space-1',1795721037,NULL);
