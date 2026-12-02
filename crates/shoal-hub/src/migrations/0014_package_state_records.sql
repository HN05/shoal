-- What a machine recorded of sending a space's packages moves into the
-- space's record, which leaves out what it has not recorded.
CREATE TABLE hub_package_states_record (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO hub_package_states_record(space_id, record)
    SELECT space_id, json_patch('{}', json_object('sent', sent, 'tried_at', tried_at,
        'unsent_since', unsent_since))
    FROM hub_package_states;
DROP TABLE hub_package_states;
ALTER TABLE hub_package_states_record RENAME TO hub_package_states;
