-- The any_space permission is control_any_space. The migration's field step
-- renames it in the records before this, and an approval request that binds
-- it names the new key.
UPDATE access_requests SET target_key = 'action/control_any_space'
    WHERE target_key = 'action/any_space';
