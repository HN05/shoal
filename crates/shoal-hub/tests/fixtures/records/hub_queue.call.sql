-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','key-laptop',1,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_queue(seq,member_id,call,record,expires_at,delivering) VALUES (1,'laptop','{"message":{"name":"repo","lifetime":"lasting","seq":1}}','{"sender":"desk","summary":"a call","queued_at":1}',100,0);
INSERT INTO hub_queue(seq,member_id,call,record,expires_at,delivering) VALUES (2,'laptop','{"release":"0.22.1","message":{"tell":{"told":{}}}}','{"sender":"desk","summary":"a call","queued_at":2}',100,0);
COMMIT;
