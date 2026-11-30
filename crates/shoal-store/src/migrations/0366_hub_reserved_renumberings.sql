-- A machine's number without a space, as of a removed space's issue
-- proposals, whose place `number` takes, since another machine's space
-- held it first.
ALTER TABLE hub_numbers ADD COLUMN reserved INTEGER
    CHECK(reserved IS NULL OR space_id IS NULL);

CREATE UNIQUE INDEX hub_numbers_reserved ON hub_numbers(member_id, reserved)
    WHERE reserved IS NOT NULL;
