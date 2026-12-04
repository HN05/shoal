-- The table came with migration 379, and hub migration 24 made it anew as
-- the start's only record, without the rows of the holders' copies.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
-- At hub migration 24, which makes the table anew:
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-0',1,'{"pooled_at":1}','{"release":"0.22.1","message":{"tell":{"told":{}}}}');
INSERT INTO hub_pool(space_id,number,record,task) VALUES ('space-1',2,'{"pooled_at":1}','{"message":{"name":"repo","lifetime":"lasting","seq":1}}');
