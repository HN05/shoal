-- A request the user decides names space 0, which stands for them, as its
-- decider, so the column takes NOT NULL. Its indexes come back after the
-- rebuild, and the one on deciders covers every row now.
PRAGMA legacy_alter_table=ON;

CREATE TABLE access_requests_decider (
    id TEXT PRIMARY KEY,
    space_id TEXT REFERENCES spaces(id) ON DELETE CASCADE,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    proposer_id TEXT,
    target_key TEXT NOT NULL,
    name TEXT NOT NULL,
    status TEXT NOT NULL,
    decider TEXT NOT NULL,
    gate TEXT,
    operation TEXT,
    record TEXT NOT NULL CHECK (json_valid(record)),
    active INTEGER NOT NULL DEFAULT 1 CHECK(active IN (0,1)),
    number INTEGER NOT NULL DEFAULT 0,
    space_number INTEGER NOT NULL DEFAULT 0,
    CHECK((space_id IS NULL) <> (repository_id IS NULL)),
    CHECK((repository_id IS NULL) = (proposer_id IS NULL))
);
INSERT INTO access_requests_decider(id,space_id,repository_id,proposer_id,target_key,name,status,
        decider,gate,operation,record,active,number,space_number)
    SELECT id,space_id,repository_id,proposer_id,target_key,name,status,
            COALESCE(decider,'00000000-0000-0000-0000-000000000000'),gate,operation,record,active,
            number,space_number
        FROM access_requests;
DROP TABLE access_requests;
ALTER TABLE access_requests_decider RENAME TO access_requests;
CREATE UNIQUE INDEX access_request_name
    ON access_requests(space_id,target_key,name) WHERE active=1;
CREATE INDEX access_request_target ON access_requests(space_id,target_key);
CREATE UNIQUE INDEX access_request_number ON access_requests(space_number, number);
CREATE INDEX access_request_repository ON access_requests(repository_id);
CREATE INDEX access_request_decider ON access_requests(decider);
CREATE INDEX access_request_proposer ON access_requests(proposer_id)
    WHERE proposer_id IS NOT NULL;

PRAGMA legacy_alter_table=OFF;
