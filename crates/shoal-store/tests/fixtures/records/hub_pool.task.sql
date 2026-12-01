-- The table came with migration 379.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
-- At core migration 379, which creates the table:
INSERT INTO hub_pool(space_id,holder,pooled_at,task) VALUES ('space-0','laptop',1,'{"release":"0.22.1","message":{"tell":{"told":{}}}}');
INSERT INTO hub_pool(space_id,holder,pooled_at,task) VALUES ('space-1','laptop',1,'{"message":{"name":"repo","lifetime":"lasting","seq":1}}');
