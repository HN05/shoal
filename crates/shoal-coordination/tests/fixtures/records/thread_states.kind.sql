-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO threads(id,space_number,number) VALUES (1,3,1),(2,3,2),(3,3,3),(4,3,4),(5,3,5),(6,3,6),(7,3,7),(8,3,8),(9,3,9),(10,3,10),(11,3,11),(12,3,12);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES
    (1,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"question","name":"Which database?","created_at":1795721037}'),
    (2,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"request","name":"Which database?","created_at":1795721037}'),
    (3,'work','space','lead','work',1,'should-fix',7,'fixed','user',1795721100,NULL,'{"kind":"review","name":"Which database?","created_at":1795721037,"holder_name":"worker","holder_number":3,"opener_name":"lead","opener_number":2,"resolver_id":"00000000-0000-0000-0000-000000000000"}'),
    (4,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,'wont-fix','space',1795721100,'{"reason":"the caller checks"}','{"kind":"question","name":"Which database?","created_at":1795721037,"resolver_id":"work"}'),
    (5,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,'deferred','space',1795721100,'{"issue":"#12"}','{"kind":"question","name":"Which database?","created_at":1795721037,"resolver_id":"work"}'),
    (6,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,'duplicate','space',1795721100,'{"of":{"space_number":3,"item":2,"number":"3.2"}}','{"kind":"question","name":"Which database?","created_at":1795721037,"resolver_id":"work"}'),
    (7,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,'closed','space',1795721100,'{"cause":"completion"}','{"kind":"question","name":"Which database?","created_at":1795721037,"resolver_id":"work"}'),
    (8,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,'blocker',NULL,'answered','user',1795721100,NULL,'{"kind":"question","name":"Which database?","created_at":1795721037,"resolver_id":"00000000-0000-0000-0000-000000000000"}'),
    (9,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,'nit',NULL,'done','space',1795721100,NULL,'{"kind":"question","name":"Which database?","created_at":1795721037,"resolver_id":"work"}'),
    (10,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,'false-positive','space',1795721100,'{"reason":"the caller checks"}','{"kind":"question","name":"Which database?","created_at":1795721037,"resolver_id":"work"}'),
    (11,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,'withdrawn','shoal',1795721100,NULL,'{"kind":"question","name":"Which database?","created_at":1795721037}'),
    (12,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,'closed','shoal',1795721100,'{"cause":"removal"}','{"kind":"question","name":"Which database?","created_at":1795721037,"resolver_id":"work"}');
COMMIT;

-- At coordination migration 10, a reviewer's finding, which its holder
-- settles:
INSERT INTO threads(id,space_number,number) VALUES (13,3,13);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,severity,record)
    VALUES (13,'work','space','reviewer','work','nit',
        '{"created_at":1795721037,"kind":"review","name":"Which database?","reviewer":true}');
