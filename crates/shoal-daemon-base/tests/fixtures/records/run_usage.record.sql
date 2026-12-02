-- Rows as migration 299, which created the runs table, wrote them: the
-- peak and duration in columns, and none for a CI job's run kept before.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
INSERT INTO run_usage(repository_id,kind,key,ended_at,peak_memory,duration,whole,oom_killed)
    VALUES ('repo','command','{"named":"test"}',1,100,10,1,0);
INSERT INTO run_usage(repository_id,kind,key,ended_at,peak_memory,duration,whole,oom_killed)
    VALUES ('repo','ci_job','["ci.yml","rust"]',1,900,NULL,1,0);
