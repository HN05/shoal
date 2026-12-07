-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',NULL,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_queue(seq,member_id,call,record,expires_at,delivering) VALUES (1,'laptop','{"release":"0.26.1","message":{"tell":{"told":{}}}}','{"sender":"desk","sender_space":"space-0","summary":"a call","queued_at":1}',604801,0);
INSERT INTO hub_queue(seq,member_id,call,record,expires_at,delivering) VALUES (2,'laptop','{"message":{"tell":{"told":{}}}}','{"sender":"desk","summary":"a call","queued_at":1}',604801,1);
COMMIT;
