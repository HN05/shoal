-- Rows as v0.21.0, the floor, wrote them: the message alone.
-- Rows that record their release came with migration 356.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
INSERT INTO hub_queue(member_id,sender_id,call,summary,queued_at,expires_at) VALUES ('laptop','desk','{"name":"repo","lifetime":"lasting","seq":1}','a call',1,100);
-- At core migration 356, which records the release:
INSERT INTO hub_queue(member_id,sender_id,call,summary,queued_at,expires_at) VALUES ('laptop','desk','{"release":"0.22.1","message":{"tell":{"told":{}}}}','a call',2,100);
