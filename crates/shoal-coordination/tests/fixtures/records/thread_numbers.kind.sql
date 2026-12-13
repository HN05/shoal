-- Rows as v0.26.1, the floor, wrote them: the migration numbers each
-- thread for the spaces that take part in it, past the numbers each holds.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES
    ('lead',NULL,2,NULL,NULL,'/lead',0,'{"name":"lead","created_at":0}',NULL),
    ('work',NULL,3,NULL,NULL,'/work',0,'{"name":"work","created_at":0}',NULL),
    ('side',NULL,4,NULL,NULL,'/side',0,'{"name":"side","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES
    ('lead','00000000-0000-0000-0000-000000000000'),
    ('work','lead'),
    ('side','lead');
INSERT INTO threads(id,space_number,number) VALUES (1,2,1),(2,2,2),(3,3,1);
INSERT INTO thread_states(id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,resolved_at,outcome_details,record) VALUES
    (1,'lead','space','lead','work',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"question","name":"Which database?","created_at":1795721037}'),
    (2,'lead','space','lead','side',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"request","name":"Port it","created_at":1795721037}'),
    (3,'work','space','work','lead',0,NULL,NULL,NULL,NULL,NULL,NULL,'{"kind":"question","name":"Which port?","created_at":1795721037}');
INSERT INTO thread_holders(thread_id,space_id) VALUES (1,'work'),(2,'side'),(3,'lead');
INSERT INTO thread_links(space_id,thread_id) VALUES ('work',2);
COMMIT;
