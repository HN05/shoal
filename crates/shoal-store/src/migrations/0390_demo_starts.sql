-- Each demo start the daemon drives, by the launch ID its client picked: its
-- state, what it places and, while it replaces a demo, that demo's
-- execution. A start in `replacing` or `placing` claims its demo's name; a
-- running or failed one stays a while, so a request sent again after a
-- restart answers it.
CREATE TABLE demo_starts (
    launch_id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('replacing','placing','running','failed')),
    replaces TEXT CHECK((state = 'replacing') = (replaces IS NOT NULL)),
    error TEXT CHECK((state = 'failed') = (error IS NOT NULL)),
    changed_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
);
CREATE UNIQUE INDEX demo_start_claims ON demo_starts(workspace_id, name)
    WHERE state IN ('replacing','placing');
