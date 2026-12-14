-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO session_cleanup(id,owner,origin) VALUES ('close-0','{"demo":"launch-1"}','{"data":{"socket":"/run/zmx"},"group":"shoal","host":"zmx","instance":"16435:1795721037","nested":{"data":{"socket":"/run/herdr"},"group":"shoal","host":"herdr","instance":"1","nested":{"host":"rex"},"owned":true,"place":"pane-1"},"owned":true,"place":"demo"}');
INSERT INTO session_cleanup(id,owner,origin) VALUES ('close-1','{"demo":"launch-1"}','{"host":"rex"}');
INSERT INTO session_cleanup(id,owner,origin) VALUES ('close-2','{"demo":"launch-1"}','{"host":"tmux"}');
INSERT INTO session_cleanup(id,owner,origin) VALUES ('close-3','{"demo":"launch-1"}','{"host":"zellij"}');
INSERT INTO session_cleanup(id,owner,origin) VALUES ('close-4','{"demo":"launch-1"}','{"host":"terminal"}');
INSERT INTO session_cleanup(id,owner,origin) VALUES ('close-5','{"demo":"launch-1"}','{"host":"herdr"}');
INSERT INTO session_cleanup(id,owner,origin) VALUES ('close-6','{"demo":"launch-1"}','{"host":"tmux","place":"demo","owned":true}');
COMMIT;
-- In another database:
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO session_cleanup(id,owner,origin) VALUES ('close-space','{"space":"work"}','{"host":"zmx","place":"demo","owned":true}');
COMMIT;
