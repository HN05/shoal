-- What dark machines lagged, had busy and had tried, and the calls the hub
-- holds for offline machines, move into the store's records, which the
-- migration's Rust appended before this drops their tables.
DROP TABLE hub_dark_lags;
DROP TABLE hub_dark_busy;
DROP TABLE hub_dark_tried;
DROP TABLE hub_queue;
