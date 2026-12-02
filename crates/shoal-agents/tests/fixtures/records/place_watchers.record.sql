-- Rows as core migration 363, which created the table, wrote them.
INSERT INTO spaces(id,name) VALUES ('space-0','space-0');
INSERT INTO place_watchers(space_id,host,server,place,instance,kept_at,watcher_pid,watcher_birth)
    VALUES ('space-0','zmx','default','demo','16435:1795721037','abc123',4242,'1795721037'),
        ('space-0','tmux','default','demo',NULL,NULL,4243,'1795721038');
INSERT INTO place_watcher_env(space_id,host,server,place,name,value)
    VALUES ('space-0','zmx','default','demo','ZMX_SESSION','demo');
