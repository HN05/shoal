-- The `keep_awake` level the user put in effect with `shoal caffeinate`,
-- since `since`, until `until`, or until the machine next wakes when
-- `until` is null. No row while the config's level holds.
CREATE TABLE machine_caffeine (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    since INTEGER NOT NULL,
    level TEXT NOT NULL CHECK(level IN ('off','handover','finish','on')),
    until INTEGER
);
