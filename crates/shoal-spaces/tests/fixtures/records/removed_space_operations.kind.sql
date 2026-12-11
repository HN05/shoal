-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO claims(id) VALUES (7);
INSERT INTO removed_spaces(space_id,repository_id,chat,expires_at,record) VALUES ('space-0',NULL,1,4102444800,'{"cause":"manual","chat":{"mode":"chat"},"links":{"issues":[],"opened":[],"prs":[],"related":[]},"removed_at":1,"name":"space-0"}');
INSERT INTO removed_spaces(space_id,repository_id,chat,expires_at,record) VALUES ('space-1',NULL,1,4102444800,'{"cause":"manual","chat":{"mode":"chat"},"links":{"issues":[],"opened":[],"prs":[],"related":[]},"removed_at":1,"name":"space-1"}');
INSERT INTO removed_space_operations(id,subject,kind,state,claim,record,created_at) VALUES (1,'space-0','import','claiming',NULL,'{"ticket":"ticket-0"}',1);
INSERT INTO removed_space_operations(id,subject,kind,state,claim,record,created_at) VALUES (2,'space-1','move','delivering',NULL,'{"machine":"laptop","member":"machine-1","ticket":"ticket-1"}',1);
INSERT INTO removed_space_operations(id,subject,kind,state,claim,record,created_at) VALUES (3,'space-1','move','settling',7,'{"machine":"laptop","member":"machine-1","ticket":"ticket-2"}',1);
COMMIT;
