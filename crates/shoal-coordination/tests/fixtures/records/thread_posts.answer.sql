-- Posts gained surfaces and answers after v0.21.0, the floor:
-- rows as migration 300 first allowed them.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener)
    VALUES (1,'work',3,1,'question','Which database?',1,'space');
-- At core migration 300, which added the surfaces and answers of posts:
INSERT INTO thread_posts(thread_id,created_at,side,sender,sender_id,text,answer)
    VALUES (1,1,'opener','space','work','Which database?','{"action":"pick","post":4,"values":{"database":"sqlite"}}');
INSERT INTO thread_posts(thread_id,created_at,side,sender,sender_id,text,answer)
    VALUES (1,1,'opener','space','work','Which database?','{"action":"choice-1"}');
