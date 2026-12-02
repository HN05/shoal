-- Rows as the migration that named the table wrote them: since when in a
-- column, none where it is unknown.
INSERT INTO hub_members(id,kind,name,public_key,joined_at) VALUES ('laptop','machine','laptop','key-laptop',1);
INSERT INTO hub_dark_lags(space_id,member_id,since) VALUES ('space-0','laptop',1700000000),('space-1','laptop',NULL);
