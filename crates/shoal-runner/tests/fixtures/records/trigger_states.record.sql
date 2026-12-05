-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO trigger_states(scope,name,paused,record) VALUES ('global','nightly',0,'{"created_at":1700000000,"counted_from":1700000600,"last_fired_at":1700000300}');
INSERT INTO trigger_states(scope,name,paused,record) VALUES ('global','weekly',1,'{"created_at":1700000000,"counted_from":1700000000,"last_fired_at":null}');
COMMIT;
