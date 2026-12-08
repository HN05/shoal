-- Approval requests move into coordination's records. A request its
-- repository owns holds the number of the space that proposed it, which
-- spaces' numbering reads, so core keeps those holds in a table of their
-- own, from the rows that hold them now. The requests' table stays,
-- unread, for coordination's migration that moves its rows, until the
-- floor passes that migration.
CREATE TABLE space_number_holds (
    request_id TEXT PRIMARY KEY,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    number INTEGER NOT NULL
);
CREATE INDEX space_number_holds_number ON space_number_holds(number);
INSERT INTO space_number_holds(request_id,repository_id,number)
    SELECT id,repository_id,space_number FROM access_requests
        WHERE space_id IS NULL AND repository_id IS NOT NULL;
DROP VIEW space_numbers;
CREATE VIEW space_numbers AS
    SELECT number FROM spaces WHERE number IS NOT NULL
    UNION ALL SELECT number FROM space_number_holds;
