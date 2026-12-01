-- Rows as v0.21.0, the floor, wrote them: each record also holds
-- the workspace, number, repository and expiry its columns hold.
INSERT INTO repositories(id,path,source,last_used)
    VALUES ('repo','/repo','/repo',1);
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record)
    VALUES ('work',1,'repo',100,'{"workspace_id":"work","repository_id":"repo","number":1,"name":"before","cause":"manual","branch":"topic","head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","files_omitted":true,"created_at":1,"expires_at":100}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record)
    VALUES ('work',2,'repo',101,'{"workspace_id":"work","repository_id":"repo","number":2,"cause":"agent_stopped","branch":null,"head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","files_omitted":false,"created_at":2,"expires_at":101}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record)
    VALUES ('work',3,'repo',102,'{"workspace_id":"work","repository_id":"repo","number":3,"cause":"restore","branch":"topic","head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","files_omitted":false,"created_at":3,"expires_at":102}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record)
    VALUES ('work',4,'repo',103,'{"workspace_id":"work","repository_id":"repo","number":4,"cause":"removal","branch":"topic","head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","files_omitted":false,"created_at":4,"expires_at":103}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record)
    VALUES ('work',5,'repo',104,'{"workspace_id":"work","repository_id":"repo","number":5,"cause":"start","branch":"copy","head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","files_omitted":false,"created_at":5,"expires_at":104}');
INSERT INTO checkpoints(workspace_id,number,repository_id,expires_at,record)
    VALUES ('work',6,'repo',105,'{"workspace_id":"work","repository_id":"repo","number":6,"cause":"refresh","branch":"copy","head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","files_omitted":false,"created_at":6,"expires_at":105}');
