-- The deliveries from other machines that each alert stands for, so that a
-- delivery its sender sends again queues no second alert.
CREATE TABLE alert_deliveries (
    delivery TEXT PRIMARY KEY,
    alert_id INTEGER NOT NULL REFERENCES alerts(id) ON DELETE CASCADE ON UPDATE CASCADE
) WITHOUT ROWID;
CREATE INDEX alert_deliveries_alert ON alert_deliveries(alert_id);
