-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_outbox(seq,call) VALUES (1,'{"message":{"name":"repo","lifetime":"lasting","seq":1}}');
INSERT INTO hub_outbox(seq,call) VALUES (2,'{"release":"0.22.1","message":{"tell":{"told":{}}}}');
COMMIT;
