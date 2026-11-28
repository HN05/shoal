-- A post keeps the place of the alert that carried it beside its number,
-- which a hub may give a newer alert, so a read or a retraction acts on that
-- alert alone. Migration 346 gave each alert the place of its number.
ALTER TABLE thread_posts ADD COLUMN alert_seq INTEGER;
UPDATE thread_posts SET alert_seq=alert_id WHERE alert_id IS NOT NULL;
