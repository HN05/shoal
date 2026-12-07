-- What the agents schema keeps of each space beside its executions moves
-- into the store's records, which the migration's Rust appended
-- before this drops the tables.
DROP TABLE space_sleep;
DROP TABLE space_wake_timers;
DROP TABLE space_engagement;
DROP TABLE reply_times;
DROP TABLE agent_oom_kills;
DROP TABLE owned_places;
DROP TABLE place_watchers;
