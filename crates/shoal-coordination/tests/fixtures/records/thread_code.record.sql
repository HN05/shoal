-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,holder_id)
    VALUES (1,'work',3,1,'question','Lexer',1795721037,'space','work');
INSERT INTO thread_posts(id,thread_id,created_at,side,sender,sender_id,text)
    VALUES (1,1,1795721037,'opener','space','work','Here');
INSERT INTO thread_code(post_id,space_id,space_name,repository_id,commit_id,path,start,end,
        blob,snippet,latest_path,latest_start,latest_end,latest_blob,state)
    VALUES (1,'work','worker','repo','4b825dc642cb6eb9a060e54bf8d69288fbee4904','src/lib.rs',
        1,1,'e69de29bb2d1d6434b8b29ae775ad8c2e48c5391','fn lex() {}','src/lexer.rs',2,2,
        '5716ca5987cbf97d6bb54920bea6adde242d87e6','changed');
INSERT INTO thread_code(post_id,space_id,space_name,repository_id,path,latest_path,state)
    VALUES (1,'work','worker','repo','docs','docs','unchanged');
