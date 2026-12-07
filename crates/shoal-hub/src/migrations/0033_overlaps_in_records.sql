-- The overlapping pairs and their deliveries move into the store's
-- records, which the migration's Rust appended before this drops their
-- tables. A delivery now goes with its pair.
DROP TABLE hub_issue_overlap_deliveries;
DROP TABLE hub_issue_overlaps;
