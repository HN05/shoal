-- Rows as v0.21.0, the floor, wrote them: the sender, summary and time in
-- columns.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1),('desk','machine','desk','key-desk',1);
INSERT INTO hub_queue(member_id,sender_id,sender_space,call,summary,queued_at,expires_at) VALUES ('laptop','desk','space-0','{}','a call',1,100);
INSERT INTO hub_queue(member_id,sender_id,call,summary,queued_at,expires_at) VALUES ('laptop','desk','{}','a call',2,100);
