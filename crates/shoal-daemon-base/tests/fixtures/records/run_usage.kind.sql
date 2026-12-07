-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO repositories(id,path,name,contribution,record) VALUES ('repo','/repo',NULL,0,'{"source":"/repo","last_used":1,"workspaces_dir":"/","shared_url":null}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','ci_job','["ci.yml","rust"]',NULL,1,0,1,'{"peak_memory":100,"duration":10}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','ci_job','["ci.yml","rust"]',NULL,2,1,0,'{"peak_memory":900,"duration":null}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','command','{"named":"test"}',NULL,1,1,0,'{"peak_memory":100,"duration":10}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','command','{"argv":["cargo","nextest","run","-E","test(a)"]}','["cargo","nextest","run"]',1,1,0,'{"peak_memory":100,"duration":10}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','seed_build','"seed"',NULL,1,1,0,'{"peak_memory":100,"duration":10}');
COMMIT;
-- At daemon-base migration 7, which keeps each run's estimate, pauses and stop:
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','command','{"named":"test"}',NULL,2,1,0,'{"duration":600,"estimate":2000,"pauses":[30,45],"peak_memory":1500,"stop":null}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','command','{"named":"test"}',NULL,3,0,0,'{"duration":600,"estimate":2000,"pauses":[30,45],"peak_memory":1500,"stop":"protection"}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','command','{"named":"test"}',NULL,4,0,0,'{"duration":600,"estimate":2000,"pauses":[30,45],"peak_memory":1500,"stop":"displaced"}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','command','{"named":"test"}',NULL,5,0,0,'{"duration":600,"estimate":2000,"pauses":[30,45],"peak_memory":1500,"stop":"long_pause"}');
INSERT INTO run_usage(repository_id,kind,key,family,ended_at,whole,oom_killed,record) VALUES ('repo','command','{"named":"test"}',NULL,6,0,0,'{"duration":600,"estimate":2000,"pauses":[30,45],"peak_memory":1500,"stop":"other"}');
