-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO trigger_issues(scope,name,url,record) VALUES ('global','unowned','https://forge.example/team/repo/issues/12','{"unowned_since":1700000000,"held_until":1700003600}');
INSERT INTO trigger_issues(scope,name,url,record) VALUES ('global','unowned','https://forge.example/team/repo/issues/13','{"unowned_since":1700000100,"held_until":null}');
COMMIT;
