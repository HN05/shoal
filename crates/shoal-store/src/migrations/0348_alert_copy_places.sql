-- The hub matches a mark of another machine's alert by the copy's place as
-- well as its number, which a later alert may take. Migration 346 gave
-- each copy the place of its number.
ALTER TABLE hub_user_alerts ADD COLUMN seq INTEGER NOT NULL DEFAULT 0;
UPDATE hub_user_alerts SET seq=id;
