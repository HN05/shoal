-- Rows as v0.21.0, the floor, wrote them: the record's values in columns
-- of their own.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0');
INSERT INTO space_progress(space_id,record,updated_at) VALUES ('space-0','{}',1);
INSERT INTO space_blockers(space_id,position,kind,target,name,reason,lookup_failed,step_key,step_name)
    VALUES ('space-0',0,'issue','https://example.com/o/r/issues/1','https://example.com/o/r/issues/1','waits',NULL,NULL,NULL),
        ('space-0',1,'pr','https://example.com/o/r/pulls/2','https://example.com/o/r/pulls/2','waits','503','1',NULL),
        ('space-0',2,'space','t','n','r',NULL,NULL,'Fix'),
        ('space-0',3,'launch','t','n','r',NULL,NULL,NULL),
        ('space-0',4,'ci_run','t','n','r',NULL,NULL,NULL),
        ('space-0',5,'setup','t','n','r',NULL,NULL,NULL),
        ('space-0',6,'placement','t','n','r',NULL,NULL,NULL);
