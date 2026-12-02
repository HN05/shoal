-- Rows as v0.21.0, the floor, wrote them: the number in the summary, which
-- core migration 317 moved to a column, and when it was reported in one.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
INSERT INTO hub_spaces(space_id,member_id,summary,reported_at) VALUES ('space-0','laptop','{"id":"space-0","number":3,"name":"repo","lifetime":"lasting","seq":1}',1);
