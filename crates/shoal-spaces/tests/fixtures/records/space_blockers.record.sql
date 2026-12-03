-- Rows as v0.21.0, the floor, wrote them: the record's values in columns
-- of their own.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0');
INSERT INTO space_progress(space_id,record,updated_at) VALUES ('space-0','{}',1);
INSERT INTO spaces(id,kind,name) VALUES ('space-1','chat','space-1');
INSERT INTO space_progress(space_id,record,updated_at) VALUES ('space-1','{}',1);
INSERT INTO space_issue(space_id,url) VALUES ('space-1','https://example.com/o/r/issues/42');
INSERT INTO space_blockers(space_id,position,kind,target,name,reason,lookup_failed,step_key,step_name)
    VALUES ('space-0',0,'issue','https://example.com/o/r/issues/1','https://example.com/o/r/issues/1','waits',NULL,NULL,NULL),
        ('space-0',1,'pr','https://example.com/o/r/pulls/2','https://example.com/o/r/pulls/2','waits','503','1',NULL),
        ('space-0',2,'space','t','n','r',NULL,NULL,'Fix'),
        ('space-0',3,'launch','t','n','r',NULL,NULL,NULL),
        ('space-0',4,'ci_run','t','n','r',NULL,NULL,NULL),
        ('space-0',5,'setup','t','n','r',NULL,NULL,NULL),
        ('space-0',6,'placement','t','n','r',NULL,NULL,NULL);
-- At spaces migration 2
INSERT INTO space_blockers(space_id,position,step_key,step_name,record)
    VALUES ('space-0',10,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"dependency":{"issue":"https://example.com/o/r/issues/42","state":"writing"}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',11,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"dependency":{"issue":"https://example.com/o/r/issues/42","state":"written"}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',12,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"dependency":{"issue":"https://example.com/o/r/issues/42","state":"existing"}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',13,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":"setting"}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',14,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":"unassigned"}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',23,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":"own_issue"}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',15,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":{"refused":"forge"}}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',16,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":{"refused":"other_forge"}}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',17,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":{"refused":{"kind":"issue"}}}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',18,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":{"refused":{"kind":"pr"}}}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',19,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":{"refused":{"kind":"ci"}}}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',20,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":{"refused":"disabled"}}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',21,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":{"refused":"plan"}}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-0',22,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":{"refused":"cross_repository"}}},"target":"https://example.com/o/r/issues/1"}'),
        ('space-1',0,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"shoal_only":{"reason":{"refused":{"kind":"pr"}}}},"target":"https://example.com/o/r/issues/1"}');
-- At spaces migration 13
INSERT INTO space_blockers(space_id,position,step_key,step_name,record)
    VALUES ('space-0',30,NULL,NULL,'{"kind":"issue","name":"https://example.com/o/r/issues/1","reason":"waits","recorded":{"section":{"issue":"https://example.com/o/r/issues/42","state":"listed"}},"target":"https://example.com/o/r/issues/1"}');
