-- When a kept package was built and kept, its size and the space it
-- continues within move into the package's record. The triggers that
-- delete a listed space's package name the table, so they go while it is
-- rebuilt.
DROP TRIGGER hub_packages_ended;
DROP TRIGGER hub_packages_handed_over;

CREATE TABLE hub_packages_record (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    start TEXT CHECK (json_valid(start)),
    handed_over INTEGER NOT NULL DEFAULT 0 CHECK(handed_over IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO hub_packages_record(space_id, member_id, start, handed_over, record)
    SELECT space_id, member_id, start, handed_over,
        json_patch('{}', json_object('built_at', built_at, 'size', size, 'kept_at', kept_at,
            'within', within))
    FROM hub_packages;
DROP TABLE hub_packages;
ALTER TABLE hub_packages_record RENAME TO hub_packages;
CREATE INDEX hub_packages_member ON hub_packages(member_id);

CREATE TRIGGER hub_packages_ended AFTER DELETE ON hub_spaces BEGIN
    DELETE FROM hub_packages
        WHERE space_id=OLD.space_id AND member_id=OLD.member_id;
END;

CREATE TRIGGER hub_packages_handed_over AFTER UPDATE OF member_id ON hub_spaces
    WHEN OLD.member_id <> NEW.member_id BEGIN
    DELETE FROM hub_packages
        WHERE space_id=OLD.space_id AND member_id=OLD.member_id;
END;
