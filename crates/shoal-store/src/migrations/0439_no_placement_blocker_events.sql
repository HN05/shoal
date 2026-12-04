-- A start that waits in the hub's pool has no record on any machine, so no
-- blocker waits for its placement. The events that named such a blocker,
-- which stood only while a claim was pending, go with it.
DELETE FROM space_events WHERE EXISTS (
    SELECT 1 FROM json_tree(space_events.record) AS node
    WHERE node.key = 'kind' AND node.atom = 'placement'
        AND (node.path = '$.blocker' OR node.path LIKE '%.blockers[%]'));
