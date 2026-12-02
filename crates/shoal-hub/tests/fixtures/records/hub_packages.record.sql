-- Rows as v0.21.0, the floor, wrote them: the package's fields in columns.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
INSERT INTO hub_packages(space_id,member_id,built_at,size,kept_at) VALUES ('space-0','laptop',1700000000,4096,1700000060);
INSERT INTO hub_packages(space_id,member_id,built_at,size,kept_at,within) VALUES ('space-1','laptop',1700000000,4096,1700000060,'space-0');
