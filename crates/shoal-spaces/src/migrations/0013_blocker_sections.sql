-- A blocker the forge refused as a dependency moves into the "Blocked by"
-- section of its space's assigned issue. Its record kept no issue, so a
-- space with several takes the one it linked first, and one without stays
-- in Shoal only.
UPDATE space_blockers SET record=json_set(record, '$.recorded',
    CASE WHEN assigned.url IS NULL
        THEN json_object('shoal_only', json_object('reason', 'unassigned'))
        ELSE json_object('section', json_object('issue', assigned.url, 'state', 'listing'))
    END)
FROM (SELECT b.space_id AS space_id,
        (SELECT url FROM space_issue i WHERE i.space_id=b.space_id ORDER BY i.rowid LIMIT 1)
            AS url
    FROM space_blockers b GROUP BY b.space_id) AS assigned
WHERE assigned.space_id=space_blockers.space_id
    AND json_extract(record, '$.recorded.shoal_only.reason.refused') IS NOT NULL;
