-- Rows as migration 298, which added the column, wrote them: the shape
-- they keep.
-- At core migration 298
INSERT INTO space_files(space_id,space,source,name,path,bytes,created_at,attached_by,session)
    VALUES ('space','space','handoff','f0','/files/0',0,1,'{"kind":"user"}','{"agent":"claude","file":"/sessions/s1.jsonl","integration":"claude","session":"s1","transcript":true}');
INSERT INTO space_files(space_id,space,source,name,path,bytes,created_at,attached_by,session)
    VALUES ('space','space','handoff','f1','/files/1',0,1,'{"kind":"user"}','{"agent":"codex","file":"/sessions/s2/agent.jsonl","integration":"codex","session":"s2"}');
INSERT INTO space_files(space_id,space,source,name,path,bytes,created_at,attached_by,session)
    VALUES ('space','space','handoff','f2','/files/2',0,1,'{"kind":"user"}','{"agent":"other","file":"/sessions/s3","integration":"none","session":"s3"}');
