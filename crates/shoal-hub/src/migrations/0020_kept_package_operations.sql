-- Each package the hub keeps becomes an operation of its directory's
-- operations table, which the preparation made before this SQL, and goes
-- with its space's listing. Its state says whether a hand-over sent it,
-- and its record takes its machine and start. A package whose space the
-- directory lists under another machine or none outlived its space, and
-- goes.

INSERT INTO hub_directory_operations(subject, kind, state, record)
    SELECT p.space_id, 'package',
        CASE WHEN p.handed_over THEN 'handed_over' ELSE 'kept' END,
        json_patch(p.record, json_object('member', p.member_id, 'start', json(p.start)))
    FROM hub_packages p JOIN hub_spaces s
        ON s.space_id = p.space_id AND s.member_id = p.member_id
    ORDER BY p.space_id;
-- An insert of no rows still leaves the table a sequence, which a new
-- database's table lacks.
DELETE FROM sqlite_sequence WHERE name='hub_directory_operations' AND seq=0;

DROP TABLE hub_packages;
