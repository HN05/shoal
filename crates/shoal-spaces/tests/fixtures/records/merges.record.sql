-- Rows as v0.21.0, the floor, wrote them: the record's values in columns
-- of their own.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO merges(repository_id,default_branch,workspace_id,workspace,branch,
        source_commit,previous_commit,result_commit,merged_at,method)
    VALUES ('repo','main','work','Fix login','fix-login',
        'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb',
        'cccccccccccccccccccccccccccccccccccccccc',1,'squash');
