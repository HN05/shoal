-- Rows as v0.21.0, the floor, wrote them: the message alone.
-- Rows that record their release came with migration 356.
INSERT INTO hub_outbox(call,queued_at) VALUES ('{"name":"repo","lifetime":"lasting","seq":1}',1);
-- At core migration 356, which records the release:
INSERT INTO hub_outbox(call,queued_at) VALUES ('{"release":"0.22.1","message":{"tell":{"told":{}}}}',2);
