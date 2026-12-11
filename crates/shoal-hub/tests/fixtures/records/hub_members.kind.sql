-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',1,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('desk','machine','AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI',NULL,NULL,'auto','{"name":"desk","joined_at":2,"version":"0.21.0","last_seen":3,"revoked_at":4,"present_since":5,"drop_alerted":6,"dark_at":7,"takeover_after_minutes":30}');
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('server','machine','AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwM',NULL,1,'intermittent','{"name":"server","joined_at":8,"link":{"token":8,"run":"run"},"leaving":true}');
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('phone','device','BAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQ',2,NULL,'always_on','{"name":"phone","joined_at":9}');
COMMIT;
-- At hub migration 45, the last that keeps members in their table, rows with a planned restart or proven refusals:
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('tablet','machine','BQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQU',3,NULL,'auto','{"name":"tablet","joined_at":10,"restart":{"state":"away","since":10,"dropped_at":11,"at_risk":true}}');
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('studio','machine','BgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgY',4,NULL,'auto','{"name":"studio","joined_at":12,"restart":{"state":"announced","since":12}}');
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('console','machine','BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc',5,NULL,'auto','{"name":"console","joined_at":13,"refused":{"last_at":14,"at_risk":true}}');
