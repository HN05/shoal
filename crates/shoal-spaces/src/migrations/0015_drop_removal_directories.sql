-- A workspace's record keeps the identity of the directory its removal
-- began deleting, where core's migration 430 carried the identities
-- recorded here.
DROP TABLE removal_directories;
