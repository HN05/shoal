-- An assigned issue's and a recorded item's link stay in core, where other
-- schemas read them. The rest of each row becomes a table the links schema
-- takes over, keyed on the core row. The core rows keep their rowids, which
-- order a space's assigned issues.
PRAGMA legacy_alter_table=ON;

ALTER TABLE space_issue RENAME TO space_issue_details;
CREATE TABLE space_issue (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_issue(rowid,space_id,url)
    SELECT rowid,space_id,url FROM space_issue_details;

ALTER TABLE space_items RENAME TO space_item_details;
CREATE TABLE space_items (
    space_id TEXT NOT NULL,
    relation TEXT NOT NULL CHECK(relation IN ('opened','related')),
    kind TEXT NOT NULL CHECK(kind IN ('issue','pr','ci')),
    url TEXT NOT NULL,
    PRIMARY KEY(space_id,relation,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_items(rowid,space_id,relation,kind,url)
    SELECT rowid,space_id,relation,kind,url FROM space_item_details;

PRAGMA legacy_alter_table=OFF;
