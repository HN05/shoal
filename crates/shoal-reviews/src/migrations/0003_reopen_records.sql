-- The thread of a post the reviewer ran for, and the reason a held reopen
-- posts, move into records. The reopens keep their rowids, whose order
-- lists a review's reopens.
CREATE TABLE review_answered_posts_record (
    post_id INTEGER PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO review_answered_posts_record(post_id, record)
    SELECT post_id, json_object('thread_id', thread_id) FROM review_answered_posts;
DROP TABLE review_answered_posts;
ALTER TABLE review_answered_posts_record RENAME TO review_answered_posts;

CREATE TABLE review_reopens_record (
    review_id INTEGER NOT NULL REFERENCES reviews(id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(review_id, thread_id)
);
INSERT INTO review_reopens_record(rowid, review_id, thread_id, record)
    SELECT rowid, review_id, thread_id, json_patch('{}', json_object('reason', reason))
    FROM review_reopens;
DROP TABLE review_reopens;
ALTER TABLE review_reopens_record RENAME TO review_reopens;
