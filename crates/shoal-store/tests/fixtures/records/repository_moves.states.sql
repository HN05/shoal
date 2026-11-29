-- Rows as v0.21.0, the floor, wrote them:
-- states in the shape they have now.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo-0','/repo-0','/repo-0',1);
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo-1','/repo-1','/repo-1',1);
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo-2','/repo-2','/repo-2',1);
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo-3','/repo-3','/repo-3',1);
INSERT INTO repository_moves(repository_id,source,destination,source_id,destination_id,states)
    VALUES ('repo-0','/repo-0','/moved-0','1:2','1:3','{"failed":"failed","preparing":"preparing","ready":"ready"}');
INSERT INTO repository_moves(repository_id,source,destination,source_id,destination_id,states)
    VALUES ('repo-1','/repo-1','/moved-1','1:2','1:3','{"reconciling":"reconciling","removing":"removing","stopping":"stopping"}');
INSERT INTO repository_moves(repository_id,source,destination,source_id,destination_id,states)
    VALUES ('repo-2','/repo-2','/moved-2','1:2','1:3','{"restoring":"restoring","updating":"updating"}');
INSERT INTO repository_moves(repository_id,source,destination,source_id,destination_id,states)
    VALUES ('repo-3','/repo-3','/moved-3','1:2','1:3','{}');
