-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_shared_items(kind,key,value,revision) VALUES ('file','key-0','"[pr]\nwatch_merge_runs = true\n"',1);
INSERT INTO hub_shared_items(kind,key,value,revision) VALUES ('repository','key-1','{"name":"repo","url":"https://forge.example/team/repo.git"}',2);
INSERT INTO hub_shared_items(kind,key,value,revision) VALUES ('file','gone',NULL,3);
COMMIT;
