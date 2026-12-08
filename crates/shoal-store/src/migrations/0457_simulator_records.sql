-- A simulator's record journals its lease's start and end itself, since the
-- simulators move into records. The simulators table stays, unread, for the
-- leases schema's migration that moves its rows, until the floor passes
-- that migration.
DROP TRIGGER simulator_acquired;
DROP TRIGGER simulator_released;
DROP TRIGGER simulator_deleted;
