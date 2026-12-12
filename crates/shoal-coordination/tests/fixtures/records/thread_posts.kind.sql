-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO threads(id,space_number,number) VALUES (1,3,1);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (1,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"question","name":"Which database?","created_at":1795721037}');
INSERT INTO thread_posts(id,thread_id,side,sender,sender_id,in_chat,forwards,alert_id,ui,answer,record) VALUES
    (1,1,'opener','space','work',1,1,5,NULL,NULL,'{"created_at":1795721037,"text":"Postgres?","sender_name":"worker","sender_number":3,"forwarded_to":"lead","forwarded_name":"lead","forwarded_number":2,"alert_seq":7}'),
    (2,1,'holder','shoal',NULL,0,0,NULL,'{"version":"v1.0","createSurface":{"surfaceId":"choice","catalogId":"https://a2ui.org/specification/v1_0/basic_catalog.json","components":[{"id":"root","component":"Text","text":"Which database?"}]}}',NULL,'{"created_at":1795721037,"text":"Postgres?"}'),
    (3,1,'opener','user','00000000-0000-0000-0000-000000000000',0,0,NULL,NULL,'{"post":4,"action":"pick","values":{"database":"sqlite"}}','{"created_at":1795721037,"text":"Postgres?"}'),
    (4,1,NULL,'shoal',NULL,0,0,NULL,NULL,'{"action":"choice-1"}','{"created_at":1795721037,"text":"Postgres?"}'),
    (5,1,NULL,'shoal',NULL,0,0,NULL,NULL,NULL,'{"created_at":1795721037,"text":"Postgres?"}'),
    (6,1,NULL,'space','lead',0,0,NULL,NULL,NULL,'{"created_at":1795721037,"text":"Postgres?","invited":[{"id":"side","name":"side","number":4},{"id":"00000000-0000-0000-0000-000000000000"}]}');
COMMIT;
