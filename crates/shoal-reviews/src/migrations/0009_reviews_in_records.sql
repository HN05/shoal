-- The reviews and their reopens move into the store's records, which the
-- migration's Rust appended before this drops their tables.
DROP TABLE review_reopens;
DROP TABLE reviews;
