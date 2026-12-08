-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO threads(id,space_number,number) VALUES (1,3,1);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES (1,'work','shoal',NULL,'00000000-0000-0000-0000-000000000000',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"question","name":"Which database?","created_at":1}');
INSERT INTO thread_posts(id,thread_id,side,sender,sender_id,in_chat,forwards,alert_id,ui,answer,record) VALUES (1,1,NULL,'shoal',NULL,0,0,NULL,NULL,NULL,'{"created_at":1795721037,"text":"Postgres?"}');
COMMIT;
-- At coordination migration 9
INSERT INTO edit_entries(sequence,space_id,repository_id,first,last,thread_id,made_at,record)
    VALUES (1,'work','repo',1,3,NULL,1795721037,'{}');
INSERT INTO thread_post_edits(post_id,sequence,number) VALUES (1,1,2);
