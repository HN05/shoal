-- A demo's record journals its start and stop itself, since the demos move
-- into records. The demos table stays, unread, for the demos schema's
-- migration that moves its rows, until the floor passes that migration.
DROP TRIGGER demo_started;
DROP TRIGGER demo_stopped;
