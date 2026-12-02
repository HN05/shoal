-- Rows as v0.21.0, the floor, wrote them: the times in columns.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1),('desk','machine','desk','key-desk',1);
INSERT INTO hub_value_fetches(requester,machine,setting,first_at,last_at) VALUES ('laptop','desk','forge.token',1700000000,1700000600);
