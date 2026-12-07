-- Rows as v0.26.1, the floor, wrote them: the store numbered an alert 9,
-- which went.
BEGIN;
UPDATE alert_sequence SET record='{"last":7}' WHERE id=1;
INSERT INTO alerts(id,seq,created_at,sender,recipient_id,wakes,for_user,read,in_chat,record) VALUES (9,7,0,'shoal','00000000-0000-0000-0000-000000000000',0,0,1,0,'{"kind":"message","message":"Seen"}');
DELETE FROM alerts;
COMMIT;
