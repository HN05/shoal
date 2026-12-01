-- Rows as v0.21.0, the floor, wrote them: the message alone.
-- Rows that record their release came with migration 356.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
INSERT INTO hub_packages(space_id,member_id,built_at,size,kept_at,start) VALUES ('space-0','laptop',1,10,2,'{"name":"repo","seq":1}');
-- At core migration 356, which records the release:
INSERT INTO hub_packages(space_id,member_id,built_at,size,kept_at,start) VALUES ('space-1','laptop',1,10,2,'{"release":"0.22.1","message":{"tell":{"told":{}}}}');
