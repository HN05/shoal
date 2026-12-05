-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":null,"shared_url":null}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','ci_job','["ci.yml","rust"]',NULL,1,1,0,'{"peak_memory":100,"duration":10}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','command','{"named":"test"}',NULL,1,1,0,'{"peak_memory":100,"duration":10}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','command','{"argv":["cargo","nextest","run","-E","test(a)"]}','["cargo","nextest","run"]',1,1,0,'{"peak_memory":100,"duration":10}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','seed_build','"seed"',NULL,1,1,0,'{"peak_memory":100,"duration":10}');
COMMIT;
