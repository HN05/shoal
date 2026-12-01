-- The rows of spaces whose record is gone, which a rebuild that gives their
-- tables a foreign key to `spaces` would break on. Foreign keys are on here,
-- so what references them goes too. A row that names no space, such as the
-- user's alert, stays: `NOT IN` an empty set holds even for NULL.
DELETE FROM space_parents WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_issue WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM pr_cleanup WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_items WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM pr_activity WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_item_activity WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_review WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM pending_updates WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM cleanup_grace WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_agent_state WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_progress WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_conversions WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_completion WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_turns WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_priority WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_sleep WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM alerts WHERE recipient_id IS NOT NULL AND recipient_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_pr_titles WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_turn_retries WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM gate_sessions WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM gate_verdicts WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM executions WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM agent_queue WHERE space_id IS NOT NULL AND space_id NOT IN (SELECT id FROM spaces);
DELETE FROM agent_queue WHERE space_id IS NULL AND scope_space_id IS NOT NULL
    AND scope_space_id NOT IN (SELECT id FROM spaces);
DELETE FROM agent_restarts WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_wake_timers WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM space_engagement WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM agent_oom_kills WHERE space_id NOT IN (SELECT id FROM spaces);
DELETE FROM hub_package_states WHERE space_id NOT IN (SELECT id FROM spaces);
