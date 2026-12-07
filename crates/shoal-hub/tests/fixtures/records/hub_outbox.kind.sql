-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO hub_outbox(seq,call) VALUES (1,'{"release":"0.26.1","message":{"tell":{"told":{}}}}');
INSERT INTO hub_outbox(seq,call) VALUES (2,'{"message":{"tell":{"told":{}}}}');
COMMIT;
