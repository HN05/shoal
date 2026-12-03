-- Rows as v0.21.0, the floor, wrote them: a reopen with no reason.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','work','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','work',3);
COMMIT;
INSERT INTO reviews(id,workspace_id,target,opener,agent,state,created_at)
    VALUES (1,'work','{"kind":"workspace"}','shoal','claude','running',0);
INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener)
    VALUES (1,'work',3,1,'review','Retries are unbounded',1,'shoal');
INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener)
    VALUES (2,'work',3,2,'review','The cache never expires',1,'shoal');
INSERT INTO review_reopens(review_id,thread_id) VALUES (1,1);
-- At core migration 296, which held a reopen's reason until its review's submit:
INSERT INTO review_reopens(review_id,thread_id,reason)
    VALUES (1,2,'The retry still has no limit');
