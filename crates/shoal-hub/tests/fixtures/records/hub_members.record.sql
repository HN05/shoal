-- Rows as v0.21.0, the floor, wrote them: the member's fields in columns.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
INSERT INTO hub_members(id,kind,name,public_key,joined_at,version,last_seen,revoked_at,present_since,drop_alerted,asleep_at) VALUES ('desk','machine','desk','key-desk',2,'0.21.0',3,4,5,6,7);
-- At core migration 358, which keeps how long a machine waits for its takeover:
UPDATE hub_members SET takeover_after_minutes=30 WHERE id='desk';
