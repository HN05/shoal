-- The watchers that close places with their workspaces, so the daemon starts
-- another once a watcher's process is gone, with the host variables it ran
-- with.
CREATE TABLE place_watchers (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    host TEXT NOT NULL,
    server TEXT NOT NULL,
    place TEXT NOT NULL,
    instance TEXT,
    kept_at TEXT,
    watcher_pid INTEGER NOT NULL,
    watcher_birth TEXT NOT NULL,
    PRIMARY KEY (space_id, host, server, place)
);

CREATE TABLE place_watcher_env (
    space_id TEXT NOT NULL,
    host TEXT NOT NULL,
    server TEXT NOT NULL,
    place TEXT NOT NULL,
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (space_id, host, server, place, name),
    FOREIGN KEY (space_id, host, server, place)
        REFERENCES place_watchers(space_id, host, server, place) ON DELETE CASCADE
);
