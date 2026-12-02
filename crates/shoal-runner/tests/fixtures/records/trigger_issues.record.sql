-- Rows as core migration 365, which made the table, wrote them: the
-- issue's clocks in columns.
INSERT INTO trigger_issues(scope,name,url,unowned_since,held_until) VALUES ('global','unowned','https://forge.example/team/repo/issues/12',1700000000,1700003600);
INSERT INTO trigger_issues(scope,name,url,unowned_since) VALUES ('global','unowned','https://forge.example/team/repo/issues/13',1700000100);
