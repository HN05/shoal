-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO blocker_section_items(item,pending) VALUES ('https://forge.example/o/r/issues/1',1);
INSERT INTO blocker_section_items(item,pending) VALUES ('https://forge.example/o/r/issues/2',0);
COMMIT;
