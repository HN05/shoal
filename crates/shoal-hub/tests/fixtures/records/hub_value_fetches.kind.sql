-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',2,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('desk','machine','AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI',1,NULL,'auto','{"name":"desk","joined_at":1}');
INSERT INTO hub_value_fetches(requester,machine,setting,record) VALUES ('laptop','desk','forge.token','{"first_at":1700000000,"last_at":1700000600}');
COMMIT;
