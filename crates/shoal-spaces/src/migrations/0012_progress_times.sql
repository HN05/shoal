-- When a plan last changed moves into its record, and whether the PRs show
-- it becomes a flag: nothing read the time it was published.
ALTER TABLE space_progress ADD COLUMN published INTEGER NOT NULL DEFAULT 0
    CHECK(published IN (0, 1));

UPDATE space_progress SET
    record=json_patch(record, json_object('updated_at', updated_at)),
    published=(published_at IS NOT NULL);

ALTER TABLE space_progress DROP COLUMN updated_at;

ALTER TABLE space_progress DROP COLUMN published_at;
