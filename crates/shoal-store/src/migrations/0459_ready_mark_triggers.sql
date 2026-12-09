-- The spaces' ready marks journal their events themselves since spaces
-- migration 25 moved them into records. The space_review table stays,
-- unread, until the floor passes that migration, so its rows keep no
-- triggers that would journal a mark again as a removed space's rows go.
DROP TRIGGER space_review_ready;
DROP TRIGGER space_review_ready_again;
DROP TRIGGER space_review_cleared;
