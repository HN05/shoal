-- Rows as v0.21.0, the floor, wrote them.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
BEGIN;
INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
    VALUES ('work','/work','worker','ready','abc','/admin');
INSERT INTO spaces(id,kind,repository_id,name,number) VALUES ('work','workspace','repo','worker',3);
COMMIT;
INSERT INTO space_changes(space_id,space_name,number,repository_id,author,kind,made_at,turn,
        execution_id,commit_id,path,start,end,blob,before_start,removed_count,added_count,
        latest_path,latest_start,latest_end,latest_blob,state)
    VALUES ('work','worker',1,'repo','agent','text',1795721037,3,
        '6d9b3c1e-8f2a-4b7e-9c1d-2a3b4c5d6e7f','4b825dc642cb6eb9a060e54bf8d69288fbee4904',
        'src/lib.rs',5,6,'e69de29bb2d1d6434b8b29ae775ad8c2e48c5391',4,1,2,'src/main.rs',7,8,
        '5716ca5987cbf97d6bb54920bea6adde242d87e6','changed');
INSERT INTO space_changes(space_id,space_name,number,repository_id,author,kind,made_at,path,
        size,latest_path,state)
    VALUES ('work','worker',2,'repo','others','binary',1795721037,'logo.png',2048,'logo.png',
        'unchanged');
