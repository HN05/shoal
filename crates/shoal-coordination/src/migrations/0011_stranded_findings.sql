-- The one-shot reviewer's reviews went with reviews migration 6, so the
-- findings one held while it ran reach no one: their states go with their
-- posts, holders, links and switches. Core keeps their numbers, which no
-- read finds without a state.
DELETE FROM thread_posts WHERE thread_id IN
    (SELECT id FROM thread_states WHERE opener='shoal' AND held=1);
DELETE FROM thread_holders WHERE thread_id IN
    (SELECT id FROM thread_states WHERE opener='shoal' AND held=1);
DELETE FROM thread_links WHERE thread_id IN
    (SELECT id FROM thread_states WHERE opener='shoal' AND held=1);
DELETE FROM space_current_thread WHERE thread_id IN
    (SELECT id FROM thread_states WHERE opener='shoal' AND held=1);
UPDATE edit_entries SET thread_id=NULL WHERE thread_id IN
    (SELECT id FROM thread_states WHERE opener='shoal' AND held=1);
UPDATE edit_states SET thread_id=NULL WHERE thread_id IN
    (SELECT id FROM thread_states WHERE opener='shoal' AND held=1);
DELETE FROM thread_states WHERE opener='shoal' AND held=1;
