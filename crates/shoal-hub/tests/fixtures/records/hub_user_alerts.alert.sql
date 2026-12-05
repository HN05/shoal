-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_user_alerts(member_id,id,alert,read_marked,deleted,record) VALUES ('laptop',1,'{"message":{"lifetime":"lasting","name":"repo","seq":1}}',0,0,'{"seq":1}');
INSERT INTO hub_user_alerts(member_id,id,alert,read_marked,deleted,record) VALUES ('laptop',2,'{"release":"0.22.1","message":{"tell":{"told":{}}}}',0,0,'{"seq":0}');
COMMIT;
