-- A pair's record keeps when the hub found the pair, which names its
-- deliveries. A pair found before then counts as found when its latest
-- delivery began.
UPDATE hub_issue_overlaps
    SET record = json_set(record, '$.found_at', json_extract(record, '$.attempted_at'));
