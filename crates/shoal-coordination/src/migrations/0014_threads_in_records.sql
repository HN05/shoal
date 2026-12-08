-- Threads' records, their posts, their earlier holders, the spaces that
-- linked them or work for them, the files posts sent and the code they
-- point at move into the store's records, which the migration's Rust
-- appended before this drops their tables. Core keeps each thread's row
-- and number, which other schemas' tables refer to.
DROP TABLE thread_post_files;
DROP TABLE thread_code;
DROP TABLE thread_holders;
DROP TABLE thread_links;
DROP TABLE space_current_thread;
DROP TABLE thread_posts;
DROP TABLE thread_states;
