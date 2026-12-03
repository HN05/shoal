-- What a machine recorded of sending each space's packages becomes an
-- operation of the machine's operations table, which the preparation made
-- before this SQL. Its record stays as it was, and its state says whether
-- the space had changes the hub's package lacked.
INSERT INTO hub_member_operations(subject, kind, state, record)
    SELECT space_id, 'package',
        CASE WHEN json_extract(record, '$.unsent_since') IS NULL THEN 'current'
            ELSE 'changed' END,
        record
    FROM hub_package_states
    ORDER BY space_id;
-- An insert of no rows still leaves the table a sequence, which a new
-- database's table lacks.
DELETE FROM sqlite_sequence WHERE name='hub_member_operations' AND seq=0;

DROP TABLE hub_package_states;
