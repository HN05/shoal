-- The hub's record of a sleeping machine becomes its record of a machine
-- that went dark, as by a sleep or a shutdown it announced.
ALTER TABLE hub_members RENAME COLUMN asleep_at TO dark_at;
ALTER TABLE hub_sleep_lags RENAME TO hub_dark_lags;
DROP INDEX hub_sleep_lags_member;
CREATE INDEX hub_dark_lags_member ON hub_dark_lags(member_id);
