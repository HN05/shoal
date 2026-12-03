-- Each repository move becomes an operation of the repositories' operations
-- table, which the preparation made before this SQL: a move whose records
-- name its destination stands switched, and any other moving.
INSERT INTO repository_operations(subject, kind, state, record)
    SELECT repository_id,
        'move',
        CASE switched WHEN 1 THEN 'switched' ELSE 'moving' END,
        json_object('source', source, 'destination', destination,
            'source_id', source_id, 'destination_id', destination_id,
            'states', json(states))
    FROM repository_moves
    ORDER BY rowid;

DROP TABLE repository_moves;
