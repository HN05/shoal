-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO threads(id,space_number,number) VALUES (1,3,1);
INSERT INTO threads(id,space_number,number) VALUES (2,3,2);
INSERT INTO threads(id,space_number,number) VALUES (3,3,3);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (1,'work','space',NULL,'work',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"question","name":"Which database?","created_at":1795721037}');
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (2,'work','space',NULL,'work',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"request","name":"Which database?","created_at":1795721037}');
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (3,'work','space','lead','fix',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"review","name":"Which database?","created_at":1795721037,"holder_name":"worker","holder_number":3,"opener_name":"lead","opener_number":2,"resolver_id":"work"}');
COMMIT;

-- At coordination migration 10, a reviewer's finding, which its holder
-- settles:
INSERT INTO threads(id,space_number,number) VALUES (4,3,4);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,severity,record)
    VALUES (4,'work','space','reviewer','work','nit',
        '{"created_at":1795721037,"kind":"review","name":"Which database?","reviewer":true}');
