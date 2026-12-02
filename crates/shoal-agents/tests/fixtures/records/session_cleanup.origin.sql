-- Rows as v0.21.0, the floor, wrote them:
-- places in the shape they have now, and a close that names only its host
-- and session.
INSERT INTO session_cleanup(id,host,name,owner,origin)
    VALUES ('close-0','zmx','demo','{"demo":"launch-1"}','{"data":{"socket":"/run/zmx"},"group":"shoal","host":"zmx","instance":"16435:1795721037","nested":{"data":{"socket":"/run/herdr"},"group":"shoal","host":"herdr","instance":"1","nested":{"host":"rex"},"owned":true,"place":"pane-1"},"owned":true,"place":"demo"}');
INSERT INTO session_cleanup(id,host,name,owner,origin)
    VALUES ('close-1','rex','demo','{"demo":"launch-1"}','{"host":"rex"}');
INSERT INTO session_cleanup(id,host,name,owner,origin)
    VALUES ('close-2','tmux','demo','{"demo":"launch-1"}','{"host":"tmux"}');
INSERT INTO session_cleanup(id,host,name,owner,origin)
    VALUES ('close-3','zellij','demo','{"demo":"launch-1"}','{"host":"zellij"}');
INSERT INTO session_cleanup(id,host,name,owner,origin)
    VALUES ('close-4','terminal','demo','{"demo":"launch-1"}','{"host":"terminal"}');
INSERT INTO session_cleanup(id,host,name,owner,origin)
    VALUES ('close-5','herdr','demo','{"demo":"launch-1"}','{"host":"herdr"}');
INSERT INTO session_cleanup(id,host,name,owner)
    VALUES ('close-6','tmux','demo','{"demo":"launch-1"}');
