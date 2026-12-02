-- The numbering, snapshot base, running commands and editor reports that
-- recording changes reads keep their values in records.
PRAGMA legacy_alter_table=ON;

CREATE TABLE space_change_numbers_record (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO space_change_numbers_record(space_id,record)
    SELECT space_id,json_object('last',last) FROM space_change_numbers;
DROP TABLE space_change_numbers;
ALTER TABLE space_change_numbers_record RENAME TO space_change_numbers;

CREATE TABLE space_change_bases_record (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO space_change_bases_record(space_id,record)
    SELECT space_id,json_object('tree',tree) FROM space_change_bases;
DROP TABLE space_change_bases;
ALTER TABLE space_change_bases_record RENAME TO space_change_bases;

CREATE TABLE space_change_commands_record (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    call TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, call)
);
INSERT INTO space_change_commands_record(space_id,call,record)
    SELECT space_id,call,json_object('started_at',started_at) FROM space_change_commands;
DROP TABLE space_change_commands;
ALTER TABLE space_change_commands_record RENAME TO space_change_commands;

CREATE TABLE space_edit_reports_record (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, path)
);
INSERT INTO space_edit_reports_record(space_id,path,record)
    SELECT space_id,path,json_object('at',at) FROM space_edit_reports;
DROP TABLE space_edit_reports;
ALTER TABLE space_edit_reports_record RENAME TO space_edit_reports;

PRAGMA legacy_alter_table=OFF;
