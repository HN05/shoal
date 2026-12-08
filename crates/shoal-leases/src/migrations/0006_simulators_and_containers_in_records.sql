-- The simulators, their clean requests and the container projects move into
-- the store's records, which the migration's Rust appended before this drops
-- this schema's tables. Core keeps its simulators table, unread, until the
-- floor passes this migration.
DROP TABLE simulator_clean_requests;
DROP TABLE container_projects;
