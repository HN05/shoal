-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO claims(id) VALUES (7);
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',NULL,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_spaces(space_id,member_id,summary,record) VALUES ('space-0','laptop','{"message":{}}','{"number":1,"reported_at":1}');
INSERT INTO hub_spaces(space_id,member_id,summary,record) VALUES ('space-1','laptop','{"message":{}}','{"number":2,"reported_at":1}');
INSERT INTO hub_spaces(space_id,member_id,summary,record) VALUES ('space-2','laptop','{"message":{}}','{"number":3,"reported_at":1}');
INSERT INTO hub_directory_operations(id,subject,kind,state,claim,record,created_at) VALUES (1,'space-0','package','kept',7,'{"member":"laptop","built_at":1700000000,"size":4096,"kept_at":1700000060}',1796480509);
INSERT INTO hub_directory_operations(id,subject,kind,state,claim,record,created_at) VALUES (2,'space-1','package','handed_over',NULL,'{"member":"laptop","built_at":1700000000,"size":4096,"kept_at":1700000060,"within":"space-0","start":{"release":"0.22.1","message":{"name":"repo"}}}',1796480509);
INSERT INTO hub_directory_operations(id,subject,kind,state,claim,record,created_at) VALUES (3,'space-2','package','kept',NULL,'{"member":"laptop","built_at":1700000000,"size":4096,"kept_at":1700000060,"start":{"message":{"name":"repo"}}}',1796480509);
COMMIT;
