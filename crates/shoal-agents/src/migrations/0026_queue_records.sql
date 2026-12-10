-- The queue's blockers and failed launches move into the store's records,
-- which the migration's Rust appended before this drops the tables.
DROP TABLE agent_queue_blockers;
DROP TABLE failed_launches;
