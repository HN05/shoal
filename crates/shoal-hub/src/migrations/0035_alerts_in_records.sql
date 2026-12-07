-- The alert numbers the hub keeps and holds back, and its copies of the
-- machines' alerts, move into the store's records, which the migration's
-- Rust appended before this drops their tables.
DROP TABLE hub_alert_numbers;
DROP TABLE hub_freed_alert_numbers;
DROP TABLE hub_user_alerts;
