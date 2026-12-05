-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO forge_hosts(host,record) VALUES ('github.example','{"kind":"github","scheme":"https"}');
INSERT INTO forge_hosts(host,record) VALUES ('forgejo.example','{"kind":"forgejo","scheme":"https"}');
INSERT INTO forge_hosts(host,record) VALUES ('gitlab.example','{"kind":"gitlab","scheme":"https"}');
INSERT INTO forge_hosts(host,record) VALUES ('bitbucket.example','{"kind":"bitbucket","scheme":"https"}');
COMMIT;
