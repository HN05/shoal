-- The posts in findings' threads the reviewer ran for, which it runs for
-- once, whatever came of it. The scheduler deletes each once its post no
-- longer waits, as once a newer post waits.
CREATE TABLE review_answered_posts (
    post_id INTEGER PRIMARY KEY,
    thread_id INTEGER NOT NULL
);
