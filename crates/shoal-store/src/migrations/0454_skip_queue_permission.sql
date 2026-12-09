-- The `limits` permission is `skip_queue`, since it governs starting agents,
-- commands and jobs ahead of the queue. An approval of its actions names it
-- in its target; the field edits rename it in the records that hold
-- permissions.
UPDATE access_requests SET target_key = 'action/skip_queue'
    WHERE target_key = 'action/limits';
