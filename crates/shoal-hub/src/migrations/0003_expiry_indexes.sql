-- The hub drops these rows once the time a column holds passes, by a query
-- on that column alone, so each table keeps it typed and indexed.
CREATE INDEX hub_forward_nonces_expiry ON hub_forward_nonces(expires_at);
CREATE INDEX hub_move_fences_settled ON hub_move_fences(settled_at);
CREATE INDEX hub_presence_ended ON hub_presence(ended_at);
CREATE INDEX hub_freed_alert_numbers_freed ON hub_freed_alert_numbers(freed_at);
