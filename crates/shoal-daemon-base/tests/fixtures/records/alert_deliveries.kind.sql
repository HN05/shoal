-- At daemon-base migration 5, which makes the table:
BEGIN;
INSERT INTO alerts(id,seq,created_at,sender,recipient_id,wakes,for_user,read,in_chat,record) VALUES (1,1,0,'shoal','00000000-0000-0000-0000-000000000000',0,0,0,0,'{"kind":"message","message":"Seen"}');
INSERT INTO alert_deliveries(delivery,alert_id) VALUES ('laptop:7',1);
COMMIT;
