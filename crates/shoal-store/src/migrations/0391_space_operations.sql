-- Each conversion becomes an operation of the spaces' operations table,
-- which the preparation made before this SQL: its kind is the conversion's
-- target, and its state where its columns and record say it stands. The
-- record keeps its preparation, and its state replaces whether it was
-- prepared.
INSERT INTO space_operations(subject, kind, state, record)
    SELECT space_id,
        CASE target
            WHEN 'workspace' THEN 'to_workspace'
            WHEN 'chat' THEN 'to_chat'
            ELSE 'to_agent'
        END,
        CASE
            WHEN target != 'workspace' THEN 'waiting'
            WHEN json_extract(record, '$.prepared') THEN 'prepared'
            WHEN preparation IS NOT NULL THEN 'preparing'
            ELSE 'creating'
        END,
        CASE
            WHEN preparation IS NULL THEN json_remove(record, '$.prepared')
            ELSE json_set(json_remove(record, '$.prepared'), '$.preparation', preparation)
        END
    FROM space_conversions
    ORDER BY rowid;

DROP TABLE space_conversions;
