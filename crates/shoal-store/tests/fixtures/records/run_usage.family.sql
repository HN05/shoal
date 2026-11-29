-- Rows as migration 299, which created the runs table, wrote them:
-- commands without the family migration 343 fills.
INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
INSERT INTO run_usage(repository_id,kind,key,ended_at,peak_memory,duration,whole,oom_killed)
    VALUES ('repo','command','{"named":"test"}',1,100,10,1,0);
INSERT INTO run_usage(repository_id,kind,key,ended_at,peak_memory,duration,whole,oom_killed)
    VALUES ('repo','command','{"argv":["cargo","nextest","run","-E","test(a)"]}',1,100,10,1,0);
