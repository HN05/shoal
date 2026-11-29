-- How long the hub waits for each machine that went dark, as the machine
-- last said; none before it said.
ALTER TABLE hub_members ADD COLUMN takeover_after_minutes INTEGER;
