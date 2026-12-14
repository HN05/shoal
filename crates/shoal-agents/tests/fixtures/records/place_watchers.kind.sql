-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO place_watchers(space_id,host,server,place,record) VALUES ('space-0','zmx','default','demo','{"instance":"16435:1795721037","kept_at":"abc123","env":{"ZMX_SESSION":"demo"},"watcher_pid":4242,"watcher_birth":"1795721037"}');
INSERT INTO place_watchers(space_id,host,server,place,record) VALUES ('space-0','tmux','default','demo','{"watcher_pid":4243,"watcher_birth":"1795721038"}');
INSERT INTO place_watchers(space_id,host,server,place,record) VALUES ('space-0','herdr','default','demo','{"watcher_pid":4244,"watcher_birth":"1795721038"}');
INSERT INTO place_watchers(space_id,host,server,place,record) VALUES ('space-0','rex','default','demo','{"watcher_pid":4245,"watcher_birth":"1795721038"}');
INSERT INTO place_watchers(space_id,host,server,place,record) VALUES ('space-0','zellij','default','demo','{"watcher_pid":4246,"watcher_birth":"1795721038"}');
INSERT INTO place_watchers(space_id,host,server,place,record) VALUES ('space-0','terminal','default','demo','{"watcher_pid":4247,"watcher_birth":"1795721038"}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-0',1,0,'{"name":"space-0","created_at":0}');
COMMIT;
