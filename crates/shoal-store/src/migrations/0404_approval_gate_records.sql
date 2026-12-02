-- An approval request keeps its gate's step whole, and the operation that
-- pushes what it approves, in its record.
UPDATE access_requests
    SET record=json_set(record,'$.gate',
        json_set(COALESCE(json_extract(record,'$.gate'),'{}'),'$.state',gate))
    WHERE gate IS NOT NULL;
UPDATE access_requests SET record=json_set(record,'$.operation',operation)
    WHERE operation IS NOT NULL;
ALTER TABLE access_requests DROP COLUMN gate;
ALTER TABLE access_requests DROP COLUMN operation;
