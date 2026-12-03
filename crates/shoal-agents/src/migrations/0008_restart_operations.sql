-- Each restart becomes an operation of the agents' operations table, which
-- the preparation made before this SQL: begun or waiting as its row says,
-- recorded when it was. Its record keeps the agent it is for, the space
-- that asked for it, unless the user did, and how the agent restarts.
INSERT INTO agent_operations(subject, kind, state, record, created_at)
    SELECT space_id,
        'restart',
        CASE begun WHEN 1 THEN 'begun' ELSE 'waiting' END,
        CASE asked_by
            WHEN '00000000-0000-0000-0000-000000000000'
                THEN json_object('execution', execution, 'restart', json(restart))
            ELSE json_object('execution', execution, 'asked_by', asked_by,
                'restart', json(restart))
        END,
        recorded_at
    FROM agent_restarts
    ORDER BY recorded_at, rowid;
-- An insert that moved no row still starts the table's sequence, which a
-- new database's table lacks until its first row.
DELETE FROM sqlite_sequence WHERE name = 'agent_operations' AND seq = 0;

DROP TABLE agent_restarts;
