-- A parent link gets a record, which keeps what the hub listed of a parent
-- another joined machine runs. Existing links keep none.
ALTER TABLE space_parents
    ADD COLUMN record TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(record));
