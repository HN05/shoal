-- A listed space's number and when its machine reported it, and a copy's
-- number and since when its machine reported it, move into records. The
-- numbering reads them in Rust, so the view of the numbers machines hold
-- without a listed space goes. A copy's hand-over is a flag SQL checks.
DROP VIEW hub_held_numbers;

CREATE TABLE hub_spaces_record (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO hub_spaces_record(space_id, member_id, summary, record)
    SELECT space_id, member_id, summary,
        json_object('number', number, 'reported_at', reported_at)
    FROM hub_spaces;
DROP TABLE hub_spaces;
ALTER TABLE hub_spaces_record RENAME TO hub_spaces;
CREATE INDEX hub_spaces_member ON hub_spaces(member_id);

CREATE TRIGGER hub_packages_ended AFTER DELETE ON hub_spaces BEGIN
    DELETE FROM hub_packages
        WHERE space_id=OLD.space_id AND member_id=OLD.member_id;
END;

CREATE TRIGGER hub_packages_handed_over AFTER UPDATE OF member_id ON hub_spaces
    WHEN OLD.member_id <> NEW.member_id BEGIN
    DELETE FROM hub_packages
        WHERE space_id=OLD.space_id AND member_id=OLD.member_id;
END;

CREATE TABLE hub_space_copies_record (
    space_id TEXT NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    handed_over INTEGER NOT NULL DEFAULT 0 CHECK(handed_over IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, member_id)
);
INSERT INTO hub_space_copies_record(space_id, member_id, summary, handed_over, record)
    SELECT space_id, member_id, summary, handed_over,
        json_object('number', number, 'since', since)
    FROM hub_space_copies;
DROP TABLE hub_space_copies;
ALTER TABLE hub_space_copies_record RENAME TO hub_space_copies;
