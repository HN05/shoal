-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_user_alerts(member_id,id,alert,read_marked,deleted,record) VALUES ('laptop',1,'{"release":"0.26.1","message":{"name":"repo"}}',0,0,'{"seq":1}');
INSERT INTO hub_user_alerts(member_id,id,alert,read_marked,deleted,record) VALUES ('laptop',5,'{"message":{"name":"repo"}}',1,1,'{"seq":5}');
COMMIT;
