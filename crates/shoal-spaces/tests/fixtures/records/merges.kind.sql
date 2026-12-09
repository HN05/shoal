-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO merges(id,repository_id,method,record) VALUES (1,'repo','merge','{"default_branch":"main","workspace_id":"work","workspace":"Fix login","branch":"fix-login","source_commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","previous_commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","result_commit":"cccccccccccccccccccccccccccccccccccccccc","merged_at":1}');
INSERT INTO merges(id,repository_id,method,record) VALUES (2,'repo','rebase','{"default_branch":"main","workspace_id":"work","workspace":"Fix login","branch":"fix-login","source_commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","previous_commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","result_commit":"cccccccccccccccccccccccccccccccccccccccc","merged_at":1}');
INSERT INTO merges(id,repository_id,method,record) VALUES (3,'repo','squash','{"default_branch":"main","workspace_id":"work","workspace":"Fix login","branch":"fix-login","source_commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","previous_commit":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","result_commit":"cccccccccccccccccccccccccccccccccccccccc","merged_at":1}');
COMMIT;
