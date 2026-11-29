-- Whether the hub keeps a package because its machine handed the space
-- over, which outlasts the machine's risk.
ALTER TABLE hub_packages ADD COLUMN handed_over INTEGER NOT NULL DEFAULT 0
    CHECK(handed_over IN (0,1));
