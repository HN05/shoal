-- A gate session's rules no longer repeat the agent its column holds, and
-- name their instructions and cases.
UPDATE gate_sessions SET rules=json_object('instructions',rules->'$[1]','escalate',rules->'$[2]');
