-- Rows as v0.21.0, the floor, wrote them: each value in a column of its own.
-- Rows that record the place of their alert came with migration 350.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener)
    VALUES (1,'work',3,1,'question','Which database?',1,'space');
INSERT INTO thread_posts(thread_id,created_at,sender,text)
    VALUES (1,1795721037,'shoal','Postgres?');
-- At core migration 350, which records the place of a post's alert:
INSERT INTO thread_posts(thread_id,created_at,side,sender,sender_id,sender_name,sender_number,
        text,forwards,forwarded_to,forwarded_name,forwarded_number,alert_id,alert_seq)
    VALUES (1,1795721037,'opener','space','work','worker',3,'Postgres?',1,'lead','lead',2,5,7);
