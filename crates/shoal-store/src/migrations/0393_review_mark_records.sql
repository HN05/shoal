-- When a ready mark was made moves into its record, beside the space,
-- item and kind. The rebuild drops the table's triggers, so they are made
-- again as they were.
CREATE TABLE space_review_new (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    kind TEXT CHECK(kind IN ('issue','pr')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,url),
    CHECK((url='') = (kind IS NULL)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

INSERT INTO space_review_new(space_id,url,kind,record)
SELECT space_id,url,kind,json_object('created_at',created_at) FROM space_review;

DROP TABLE space_review;

ALTER TABLE space_review_new RENAME TO space_review;

CREATE TRIGGER space_review_ready AFTER INSERT ON space_review BEGIN
    SELECT journal_append('review_ready', NEW.space_id,
        json_object('kind', NEW.kind, 'url', NEW.url));
END;

CREATE TRIGGER space_review_ready_again AFTER UPDATE ON space_review BEGIN
    SELECT journal_append('review_ready', NEW.space_id,
        json_object('kind', NEW.kind, 'url', NEW.url));
END;

CREATE TRIGGER space_review_cleared AFTER DELETE ON space_review BEGIN
    SELECT journal_append('review_cleared', OLD.space_id,
        json_object('kind', OLD.kind, 'url', OLD.url));
END;
