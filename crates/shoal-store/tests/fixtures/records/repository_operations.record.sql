-- Rows as migration 428, which made the table, wrote them: a move for each
-- set of states its workspaces return to.
INSERT INTO repositories(id,path,record) VALUES ('repo-0','/repo-0','{}');
INSERT INTO repositories(id,path,record) VALUES ('repo-1','/repo-1','{}');
INSERT INTO repositories(id,path,record) VALUES ('repo-2','/repo-2','{}');
INSERT INTO repositories(id,path,record) VALUES ('repo-3','/repo-3','{}');
INSERT INTO repository_operations(subject,kind,state,record)
    VALUES ('repo-0','move','moving','{"source":"/repo-0","destination":"/moved-0","source_id":"1:2","destination_id":"1:3","states":{"failed":"failed","preparing":"preparing","ready":"ready"}}');
INSERT INTO repository_operations(subject,kind,state,record)
    VALUES ('repo-1','move','switched','{"source":"/repo-1","destination":"/moved-1","source_id":"1:2","destination_id":"1:3","states":{"reconciling":"reconciling","removing":"removing","stopping":"stopping"}}');
INSERT INTO repository_operations(subject,kind,state,record)
    VALUES ('repo-2','move','rolling_back','{"source":"/repo-2","destination":"/moved-2","source_id":"1:2","destination_id":"1:3","states":{"restoring":"restoring","updating":"updating"}}');
INSERT INTO repository_operations(subject,kind,state,record)
    VALUES ('repo-3','move','moving','{"source":"/repo-3","destination":"/moved-3","source_id":"1:2","destination_id":"1:3","states":{}}');
-- At core migration 429, which made a repository's removal an operation
INSERT INTO repositories(id,path,record) VALUES ('repo-4','/repo-4','{}');
INSERT INTO repositories(id,path,record) VALUES ('repo-5','/repo-5','{}');
INSERT INTO repository_operations(subject,kind,state,record)
    VALUES ('repo-4','removal','removing_spaces','{"directory_id":"1:2","workspace_paths":["/work/fix","/work/docs"],"unattended":true}');
INSERT INTO repository_operations(subject,kind,state,record)
    VALUES ('repo-5','removal','deleting_files','{"workspace_paths":[]}');
