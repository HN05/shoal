-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO threads(id,space_number,number) VALUES (1,3,1);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (1,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"question","name":"Which database?","created_at":1795721037}');
INSERT INTO thread_holders(thread_id,space_id) VALUES (1,'work');
COMMIT;
