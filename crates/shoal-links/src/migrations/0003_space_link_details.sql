-- What core handed over of an assigned issue's and a recorded item's row
-- takes the key of its core row, goes with it, and keeps its values in a
-- record.
CREATE TABLE space_issue_details_keyed (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id,url) REFERENCES space_issue(space_id,url) ON DELETE CASCADE
);
INSERT INTO space_issue_details_keyed(space_id,url,record)
    SELECT space_id,url,
        json_object('title',title,'error',error,'assignee',assignee,'linked_by',linked_by)
    FROM space_issue_details;
DROP TABLE space_issue_details;
ALTER TABLE space_issue_details_keyed RENAME TO space_issue_details;

CREATE TABLE space_item_details_keyed (
    space_id TEXT NOT NULL,
    relation TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,relation,url),
    FOREIGN KEY(space_id,relation,url) REFERENCES space_items(space_id,relation,url)
        ON DELETE CASCADE
);
INSERT INTO space_item_details_keyed(space_id,relation,url,record)
    SELECT space_id,relation,url,json_object('title',title,'created_at',created_at)
    FROM space_item_details;
DROP TABLE space_item_details;
ALTER TABLE space_item_details_keyed RENAME TO space_item_details;
