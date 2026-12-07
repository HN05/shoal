-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work',NULL,3,NULL,NULL,NULL,0,'{"name":"worker","created_at":0}',NULL);
INSERT INTO space_issue(space_id,url) VALUES ('work','https://forge.example/team/repo/issues/12');
INSERT INTO space_issue(space_id,url) VALUES ('work','https://forge.example/team/repo/issues/13');
INSERT INTO space_issue(space_id,url) VALUES ('work','https://forge.example/team/repo/issues/14');
INSERT INTO space_issue(space_id,url) VALUES ('work','https://forge.example/team/repo/issues/15');
INSERT INTO space_issue_details(space_id,url,record) VALUES ('work','https://forge.example/team/repo/issues/12','{"title":"Fix the login","error":"the forge refused the issue","assignee":"octocat","linked_by":"agent"}');
INSERT INTO space_issue_details(space_id,url,record) VALUES ('work','https://forge.example/team/repo/issues/13','{"title":null,"error":null,"assignee":null,"linked_by":"user"}');
INSERT INTO space_issue_details(space_id,url,record) VALUES ('work','https://forge.example/team/repo/issues/14','{"title":null,"error":null,"assignee":null,"linked_by":null}');
COMMIT;
