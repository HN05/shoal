-- The number the hub gives the repositories of an origin on every machine,
-- or a machine's repository without an origin. The machines' next reports
-- number the repositories they register.
CREATE TABLE hub_repository_numbers (
    number INTEGER PRIMARY KEY,
    origin TEXT UNIQUE,
    member_id TEXT REFERENCES hub_members(id),
    repository_id TEXT,
    UNIQUE(member_id, repository_id),
    CHECK((origin IS NULL) = (member_id IS NOT NULL AND repository_id IS NOT NULL))
);

-- Each repository row names the number it holds, so a number stays held
-- while a row does, even one whose summary another release wrote.
ALTER TABLE hub_repositories
    ADD COLUMN number INTEGER REFERENCES hub_repository_numbers(number);
