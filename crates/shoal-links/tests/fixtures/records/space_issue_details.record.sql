-- Rows as core migration 407, which handed the table over, wrote them: the
-- details in columns beside the core row.
INSERT INTO spaces(id,name,number) VALUES ('work','worker',3);
INSERT INTO space_issue(space_id,url) VALUES ('work','https://forge.example/team/repo/issues/12');
INSERT INTO space_issue(space_id,url) VALUES ('work','https://forge.example/team/repo/issues/13');
INSERT INTO space_issue(space_id,url) VALUES ('work','https://forge.example/team/repo/issues/14');
INSERT INTO space_issue_details(space_id,url,error,title,assignee,linked_by)
    VALUES ('work','https://forge.example/team/repo/issues/12','the forge refused the issue','Fix the login','octocat','agent');
INSERT INTO space_issue_details(space_id,url,linked_by)
    VALUES ('work','https://forge.example/team/repo/issues/13','user');
INSERT INTO space_issue_details(space_id,url)
    VALUES ('work','https://forge.example/team/repo/issues/14');
