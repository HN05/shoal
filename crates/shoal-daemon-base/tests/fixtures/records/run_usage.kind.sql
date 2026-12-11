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
-- At daemon-base migration 14, from which a run keeps its curve, as a log
-- entry the store appends: MessagePack, uncompressed.
INSERT INTO log(at,class,kind,key,compressed,body) VALUES (1,'state','run_usage','["repo","seed_build","\"seed\""]',0,X'84AD7265706F7369746F72795F6964A47265706FA46B696E64AA736565645F6275696C64A36B6579A473656564A472756E739189A8656E6465645F617401AB7065616B5F6D656D6F727964A86475726174696F6E0AA577686F6C65C3AA6F6F6D5F6B696C6C6564C2A8657374696D617465C0A670617573657390A473746F70C0A5637572766583AC737465705F7365636F6E647305A870726F6772616D7391A57275737463A57374657073929464CD05DC0491920002C0');
