-- A workspace's record keeps the identity of the directory its removal
-- began deleting. This schema's migrations write none of core's tables, so
-- the identities recorded here go with the table.
DROP TABLE removal_directories;
