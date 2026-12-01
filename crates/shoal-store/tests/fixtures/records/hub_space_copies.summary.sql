-- Rows as v0.21.0, the floor, wrote them: the message alone.
-- Rows that record their release came with migration 356.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
INSERT INTO hub_space_copies(space_id,member_id,summary,since) VALUES ('space-0','laptop','{"id":"space-0","number":3,"name":"repo","lifetime":"lasting","seq":1}',1);
-- At core migration 356, which records the release:
INSERT INTO hub_space_copies(space_id,member_id,number,summary,since) VALUES ('space-1','laptop',4,'{"release":"0.22.1","message":{"tell":{"told":{}}}}',2);
