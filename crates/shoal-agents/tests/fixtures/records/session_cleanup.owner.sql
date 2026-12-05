-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO session_cleanup(id,owner,origin) VALUES ('close-0','{"space":"work"}','{"host":"zmx","place":"demo","owned":true}');
INSERT INTO session_cleanup(id,owner,origin) VALUES ('close-1','{"demo":"launch-1"}','{"host":"zmx","place":"demo","owned":true}');
COMMIT;
