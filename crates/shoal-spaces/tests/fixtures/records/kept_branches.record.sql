-- Rows as v0.21.0, the floor, wrote them: the record's values in columns
-- of their own.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO kept_branches(repository_id,branch,head,kept_at)
    VALUES ('repo','topic','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',1);
