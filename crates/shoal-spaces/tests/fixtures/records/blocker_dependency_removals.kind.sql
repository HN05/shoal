-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO blocker_dependency_removals(issue,blocker,started) VALUES ('https://github.com/team/app/issues/42','https://github.com/team/app/issues/12',0);
INSERT INTO blocker_dependency_removals(issue,blocker,started) VALUES ('https://github.com/team/app/issues/42','https://github.com/team/app/issues/13',1);
COMMIT;
