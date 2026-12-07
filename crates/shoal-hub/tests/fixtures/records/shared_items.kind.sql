-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO shared_items(kind,key,value,record) VALUES ('file','key-0','"[pr]\nwatch_merge_runs = true\n"','{"hub_key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","revision":1}');
INSERT INTO shared_items(kind,key,value,record) VALUES ('repository','key-1','{"name":"repo","url":"https://forge.example/team/repo.git"}','{"hub_key":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","revision":2}');
COMMIT;
