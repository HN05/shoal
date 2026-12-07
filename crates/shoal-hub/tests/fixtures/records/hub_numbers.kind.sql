-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',1,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_numbers(number,member_id,space_id,reserved) VALUES (7,'laptop',NULL,NULL);
INSERT INTO hub_numbers(number,member_id,space_id,reserved) VALUES (8,'laptop','space-0',NULL);
INSERT INTO hub_numbers(number,member_id,space_id,reserved) VALUES (9,'laptop',NULL,5);
COMMIT;
