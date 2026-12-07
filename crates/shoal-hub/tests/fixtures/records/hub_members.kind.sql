-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',1,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('desk','machine','AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI',NULL,NULL,'auto','{"name":"desk","joined_at":2,"version":"0.21.0","last_seen":3,"revoked_at":4,"present_since":5,"drop_alerted":6,"dark_at":7,"takeover_after_minutes":30}');
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('server','machine','AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwM',NULL,1,'intermittent','{"name":"server","joined_at":8,"link":{"token":8,"run":"run"},"leaving":true}');
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('phone','device','BAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQ',2,NULL,'always_on','{"name":"phone","joined_at":9}');
COMMIT;
