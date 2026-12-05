-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work',NULL,1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO owned_places(origin_host,server,origin_place,record) VALUES ('herdr','','place-0','{"space":"work","origin":{"data":{"bin_dir":"/usr/bin"},"group":"session:01a1","nested":{"data":{"socket":"/run/zmx"},"group":"shoal","host":"zmx","instance":"16435:1795721037","nested":{"host":"herdr"},"owned":true,"place":"chat-b559"},"owned":true,"host":"herdr","place":"place-0","instance":"0:1"}}');
INSERT INTO owned_places(origin_host,server,origin_place,record) VALUES ('rex','','place-1','{"space":"work","origin":{"host":"rex","place":"place-1"}}');
INSERT INTO owned_places(origin_host,server,origin_place,record) VALUES ('zmx','','place-2','{"space":"work","origin":{"nested":{"host":"rex"},"host":"zmx","place":"place-2","instance":"2:1"}}');
INSERT INTO owned_places(origin_host,server,origin_place,record) VALUES ('tmux','','place-3','{"space":"work","origin":{"nested":{"host":"tmux"},"host":"tmux","place":"place-3"}}');
INSERT INTO owned_places(origin_host,server,origin_place,record) VALUES ('zellij','','place-4','{"space":"work","origin":{"nested":{"host":"zellij"},"host":"zellij","place":"place-4","instance":"4:1"}}');
INSERT INTO owned_places(origin_host,server,origin_place,record) VALUES ('terminal','','place-5','{"space":"work","origin":{"nested":{"host":"terminal"},"host":"terminal","place":"place-5"}}');
INSERT INTO owned_places(origin_host,server,origin_place,record) VALUES ('herdr','','','{"space":"work","origin":{"host":"herdr"}}');
COMMIT;
