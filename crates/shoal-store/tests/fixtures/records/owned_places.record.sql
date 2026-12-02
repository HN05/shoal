-- Rows as v0.21.0, the floor, wrote them: each place keeps its host, ID and
-- instance inside, and a place without an ID keeps an empty one.
INSERT INTO spaces(id,kind,name) VALUES ('work','chat','work');
INSERT INTO owned_places(host,server,place,space_id,origin)
    VALUES ('herdr','','place-0','work','{"host":"herdr","place":"place-0","instance":"0:1","data":{"bin_dir":"/usr/bin"},"group":"session:01a1","nested":{"data":{"socket":"/run/zmx"},"group":"shoal","host":"zmx","instance":"16435:1795721037","nested":{"host":"herdr"},"owned":true,"place":"chat-b559"},"owned":true}');
INSERT INTO owned_places(host,server,place,space_id,origin)
    VALUES ('rex','','place-1','work','{"host":"rex","place":"place-1"}');
INSERT INTO owned_places(host,server,place,space_id,origin)
    VALUES ('zmx','','place-2','work','{"host":"zmx","place":"place-2","instance":"2:1","nested":{"host":"rex"}}');
INSERT INTO owned_places(host,server,place,space_id,origin)
    VALUES ('tmux','','place-3','work','{"host":"tmux","place":"place-3","nested":{"host":"tmux"}}');
INSERT INTO owned_places(host,server,place,space_id,origin)
    VALUES ('zellij','','place-4','work','{"host":"zellij","place":"place-4","instance":"4:1","nested":{"host":"zellij"}}');
INSERT INTO owned_places(host,server,place,space_id,origin)
    VALUES ('terminal','','place-5','work','{"host":"terminal","place":"place-5","nested":{"host":"terminal"}}');
INSERT INTO owned_places(host,server,place,space_id,origin)
    VALUES ('herdr','','','work','{"host":"herdr","place":""}');
