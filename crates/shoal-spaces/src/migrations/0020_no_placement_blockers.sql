-- A start that waits in the hub's pool has no record on any machine, so no
-- space waits behind a placement blocker any more, and a waiting
-- preparation's launches no longer say how they run as pooled starts.
DELETE FROM space_blockers WHERE json_extract(record, '$.kind') = 'placement';
