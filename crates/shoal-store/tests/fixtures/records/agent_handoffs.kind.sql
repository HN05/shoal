-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO agent_handoffs(id,space_id,agent,session,record) VALUES (1,'chat','codex',NULL,'{"from":{"agent":"claude","integration":"claude","session":"before"},"to":{"agent":"codex","integration":"codex"}}');
INSERT INTO agent_handoffs(id,space_id,agent,session,record) VALUES (2,'chat','claude','started','{"from":{"agent":"pi","integration":"none"},"to":{"agent":"claude","integration":"claude","session":"after"}}');
COMMIT;
