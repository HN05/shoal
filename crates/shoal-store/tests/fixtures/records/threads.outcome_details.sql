-- Rows as v0.21.0, the floor, wrote them:
-- each outcome holds its kind beside what else it says.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,outcome,resolved_by,resolved_at)
    VALUES (1,'work',3,1,'review','Finding',1,'shoal','{"outcome":"false-positive","reason":"the caller checks"}','space',2);
INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,outcome,resolved_by,resolved_at)
    VALUES (2,'work',3,2,'review','Finding',1,'shoal','{"outcome":"deferred","issue":"#12"}','space',2);
INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,outcome,resolved_by,resolved_at)
    VALUES (3,'work',3,3,'review','Finding',1,'shoal','{"outcome":"duplicate","of":{"item":2,"number":"3.2","space_number":3}}','space',2);
