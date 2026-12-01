-- Rows as v0.21.0, the floor, wrote them: the message alone.
-- Rows that record their release came with migration 356.
INSERT INTO hub_user_alerts(member_id,id,alert) VALUES ('laptop',1,'{"name":"repo","lifetime":"lasting"}');
-- At core migration 356, which records the release:
INSERT INTO hub_user_alerts(member_id,id,alert) VALUES ('laptop',2,'{"release":"0.22.1","message":{"tell":{"told":{}}}}');
