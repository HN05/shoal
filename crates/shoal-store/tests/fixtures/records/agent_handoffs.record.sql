-- Rows of migration 298, which created the handoffs.
INSERT INTO agent_handoffs(space_id,agent,record) VALUES ('chat','codex','{"from":{"agent":"claude","integration":"claude","session":"before"},"to":{"agent":"codex","integration":"codex"}}');
INSERT INTO agent_handoffs(space_id,agent,record) VALUES ('chat','claude','{"from":{"agent":"pi","integration":"none"},"to":{"agent":"claude","integration":"claude","session":"after"}}');
