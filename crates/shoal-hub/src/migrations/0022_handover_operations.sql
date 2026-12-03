-- Each space taken over becomes a hand-over of the machine it was taken
-- from, an operation of the hub's operations table of machines. Its state
-- says another machine claimed it, so the machine it left retires its copy.
-- The hand-overs under way lived in memory alone, so none carries over.
INSERT INTO hub_machine_operations(subject, kind, state, record)
    SELECT member_id, 'handover', 'claimed', json_object('space', space_id)
    FROM hub_takeovers
    ORDER BY space_id;
-- An insert of no rows still leaves the table a sequence, which a new
-- database's table lacks.
DELETE FROM sqlite_sequence WHERE name='hub_machine_operations' AND seq=0;

DROP TABLE hub_takeovers;
