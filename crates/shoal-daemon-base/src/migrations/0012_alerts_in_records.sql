-- The alerts, with the copies they attach and the deliveries they stand
-- for, their sequence and what this machine keeps of a hub's numbers move
-- into the store's records, which the migration's Rust appended before
-- this drops their tables.
DROP TABLE alert_attachments;
DROP TABLE alert_deliveries;
DROP TABLE alerts;
DROP TABLE alert_sequence;
DROP TABLE hub_alert_numbering;
DROP TABLE hub_alert_numbering_spares;
DROP TABLE hub_unconfirmed_alerts;
