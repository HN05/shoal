-- Migration 477 moved the attached files and their removed spaces'
-- lifetimes into records. No other schema's table or migration reads
-- their tables.
DROP TABLE space_files;
DROP TABLE removed_space_files;
