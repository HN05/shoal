-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO threads(id,space_number,number) VALUES (1,3,1);
INSERT INTO threads(id,space_number,number) VALUES (2,3,2);
INSERT INTO threads(id,space_number,number) VALUES (3,3,3);
INSERT INTO threads(id,space_number,number) VALUES (4,3,4);
INSERT INTO threads(id,space_number,number) VALUES (5,3,5);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (1,'work','shoal',NULL,'work',0,NULL,NULL,'false-positive','space',2,'{"reason":"the caller checks"}','{"kind":"review","name":"Finding","created_at":1}');
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (2,'work','shoal',NULL,'work',0,NULL,NULL,'deferred','space',2,'{"issue":"#12"}','{"kind":"review","name":"Finding","created_at":1}');
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (3,'work','shoal',NULL,'work',0,NULL,NULL,'duplicate','space',2,'{"of":{"item":2,"number":"3.2","space_number":3}}','{"kind":"review","name":"Finding","created_at":1}');
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (4,'work','space',NULL,'work',0,NULL,NULL,'closed','shoal',2,'{"cause":"completion"}','{"kind":"question","name":"Which?","created_at":1}');
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (5,'work','space',NULL,'work',0,NULL,NULL,'closed','shoal',2,'{"cause":"removal"}','{"kind":"question","name":"Which?","created_at":1}');
COMMIT;
