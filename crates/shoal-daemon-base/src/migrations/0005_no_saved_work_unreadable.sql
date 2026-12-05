-- Startup no longer imports the files earlier releases saved for
-- `shoal resume`, so the alerts that told of one it could not read go.
DELETE FROM alerts WHERE json_extract(record, '$.kind') = 'saved_work_unreadable';
