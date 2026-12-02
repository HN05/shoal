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
INSERT INTO thread_posts(thread_id,created_at,side,sender,sender_id,text,ui)
    VALUES (1,1,'opener','space','work','Which database?','{"createSurface":{"catalogId":"https://a2ui.org/specification/v1_0/basic_catalog.json","components":[{"component":"Text","id":"root","text":"Which database?"}],"surfaceId":"choice"},"version":"v1.0"}');
