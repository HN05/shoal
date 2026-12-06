-- Rows as v0.21.0, the floor, wrote them in space_changes, which kept
-- edits before the log: a command's two hunks in one file for a thread
-- with someone else's binary file, then a call that changed a text, a
-- generated and a large file.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,holder_id)
    VALUES (1,'work',3,1,'request','Parse it',1795721037,'space','work');
INSERT INTO space_changes(space_id,space_name,number,repository_id,author,kind,made_at,turn,
        execution_id,thread_id,commit_id,path,start,end,blob,before_start,removed,added,
        removed_count,added_count,latest_path,latest_start,latest_end,latest_blob,state)
    VALUES ('work','worker',1,'repo','agent','text',1795721037,3,
        '6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f',1,'4b825dc642cb6eb9a060e54bf8d69288fbee4904',
        'src/lib.rs',5,7,'e69de29bb2d1d6434b8b29ae775ad8c2e48c5391',4,'["fn old() {}"]',
        '["fn new() {}",""]',1,2,'src/lib.rs',5,7,'e69de29bb2d1d6434b8b29ae775ad8c2e48c5391',
        'unchanged'),
    ('work','worker',2,'repo','mixed','text',1795721037,3,
        '6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f',1,'4b825dc642cb6eb9a060e54bf8d69288fbee4904',
        'src/lib.rs',10,10,'e69de29bb2d1d6434b8b29ae775ad8c2e48c5391',9,'["// gone"]','[]',1,0,
        'src/lib.rs',10,10,'e69de29bb2d1d6434b8b29ae775ad8c2e48c5391','unchanged');
INSERT INTO space_changes(space_id,space_name,number,repository_id,author,kind,made_at,turn,
        execution_id,commit_id,path,size,latest_path,state)
    VALUES ('work','worker',3,'repo','others','binary',1795721037,3,
        '6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f','4b825dc642cb6eb9a060e54bf8d69288fbee4904',
        'logo.png',2048,'logo.png','unchanged');
INSERT INTO space_changes(space_id,space_name,number,repository_id,author,kind,made_at,path,
        start,end,blob,added,added_count,latest_path,latest_start,latest_end,latest_blob,state)
    VALUES ('work','worker',4,'repo','agent','text',1795721100,'src/lib.rs',0,1,
        '5716ca5987cbf97d6bb54920bea6adde242d87e6','["//! A library."]',1,'src/lib.rs',0,1,
        '5716ca5987cbf97d6bb54920bea6adde242d87e6','unchanged');
INSERT INTO space_changes(space_id,space_name,number,repository_id,author,kind,made_at,path,
        size,latest_path,state)
    VALUES ('work','worker',5,'repo','agent','generated',1795721100,'Cargo.lock',1024,
        'Cargo.lock','unchanged'),
    ('work','worker',6,'repo','agent','large',1795721100,'model.bin',50000000,'model.bin',
        'unchanged');
