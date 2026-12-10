-- Space blockers write no line of an issue's body, so the migration's Rust
-- queues each item whose sections show one for a rewrite, which leaves the
-- issues' own lines alone and removes a section left empty.
SELECT 1;
