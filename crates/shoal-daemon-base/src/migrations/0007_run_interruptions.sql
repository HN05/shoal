-- Each run keeps what admission counted it at, the seconds of each of its
-- pauses and what Shoal stopped it for. Shoal kept none of them before.
UPDATE run_usage
    SET record = json_set(record, '$.estimate', NULL, '$.pauses', json('[]'), '$.stop', NULL);
