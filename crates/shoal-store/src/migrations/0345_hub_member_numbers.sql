-- Each member of a hub has a number, which selects it as a space's does.
-- The members the hub has not revoked take them in join order, which puts
-- the hub's own machine first, since the hub records it before it admits
-- any other. A name made only of digits would read as a number, so it
-- takes a suffix.
ALTER TABLE hub_members ADD COLUMN number INTEGER;
CREATE UNIQUE INDEX hub_member_numbers ON hub_members(number);
UPDATE hub_members SET number=(
        SELECT COUNT(*) FROM hub_members AS earlier
            WHERE earlier.revoked_at IS NULL
                AND (earlier.joined_at, earlier.id) <= (hub_members.joined_at, hub_members.id))
    WHERE revoked_at IS NULL;
UPDATE hub_members SET name=name || '-1' WHERE name NOT GLOB '*[^0-9]*';
-- A joined machine learns its number from the hub's next welcome.
ALTER TABLE hub_membership ADD COLUMN number INTEGER NOT NULL DEFAULT 0;
