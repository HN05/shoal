-- These tables move into the store's records, which the migration's Rust
-- appended before this drops them.
DROP TABLE cleanup_grace;
DROP TABLE checkpoint_numbers;
DROP TABLE chat_marks;
DROP TABLE blocker_section_items;
DROP TABLE conflicts_between_spaces;
DROP TABLE space_priority;
DROP TABLE space_holds;
DROP TABLE kept_branches;
DROP TABLE changed_on_both_sides;
DROP TABLE moved_parents;
DROP TABLE blocker_dependency_removals;
DROP TABLE blocker_dependency_writes;
