-- Each conversion becomes an operation of the spaces' operations table,
-- which the preparation made before this SQL: its kind is the conversion's
-- target, and its state where its columns and record say it stands. The
-- record takes its preparation. Migration 392 drops whether it was
-- prepared, which its state now says.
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
            WHEN preparation IS NULL THEN record
            ELSE json_set(record, '$.preparation', preparation)
        END
    FROM space_conversions
    ORDER BY rowid;

DROP TABLE space_conversions;
