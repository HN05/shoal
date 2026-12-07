-- What spaces link moves into the store's records, which the migration's
-- Rust appended before this drops the tables. Core keeps its space_items
-- and space_issue, which the Rust reads, until the floor passes this
-- migration.
DROP TABLE space_item_details;
DROP TABLE space_issue_details;
DROP TABLE space_pr_titles;
DROP TABLE pr_cleanup;
DROP TABLE issue_assignments;
DROP TABLE agent_assigned_issues;
DROP TABLE pr_activity;
DROP TABLE space_item_activity;
DROP TABLE pending_updates;
DROP TABLE merge_runs;
