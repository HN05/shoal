-- The hub's key pair, and what a machine keeps of its membership beside its
-- route and whether the hub revoked it, move into records. A key pair's
-- bytes become hex text.
CREATE TABLE hub_identity_record (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO hub_identity_record(id, record)
    SELECT id, json_object('key', lower(hex(private_key))) FROM hub_identity;
DROP TABLE hub_identity;
ALTER TABLE hub_identity_record RENAME TO hub_identity;

CREATE TABLE hub_membership_record (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    url TEXT,
    connect TEXT CHECK (json_valid(connect)),
    revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK((url IS NULL) <> (connect IS NULL))
);
INSERT INTO hub_membership_record(id, url, connect, revoked, record)
    SELECT id, url, connect, revoked,
        json_object('member', member_id, 'number', number, 'name', name,
            'joined_at', joined_at, 'key', lower(hex(private_key)), 'hub_key', hub_key,
            'name_link', name_link, 'name_revision', name_revision)
    FROM hub_membership;
DROP TABLE hub_membership;
ALTER TABLE hub_membership_record RENAME TO hub_membership;
