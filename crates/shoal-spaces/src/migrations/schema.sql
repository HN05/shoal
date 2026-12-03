-- The schema the migrations of the spaces schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-spaces -E 'test(a_new_database_takes)'

CREATE TABLE moved_parents (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    parent_id TEXT NOT NULL
);

CREATE TABLE "chat_marks" (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    thread_id INTEGER REFERENCES threads(id) ON DELETE CASCADE,
    alert TEXT CHECK (json_valid(alert)),
    CHECK((thread_id IS NULL) <> (alert IS NULL))
);

CREATE TABLE "checkpoints" (
    workspace_id TEXT NOT NULL,
    number INTEGER NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(workspace_id, number)
);

CREATE TABLE "pending_moves" (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    move_order TEXT NOT NULL CHECK (json_valid(move_order)),
    operation_id TEXT,
    created_at INTEGER NOT NULL
);

CREATE TABLE "waiting_preparations" (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    steps TEXT NOT NULL CHECK (json_valid(steps)),
    env TEXT CHECK (json_valid(env)),
    scope_space_id TEXT,
    for_agent INTEGER NOT NULL,
    waits TEXT NOT NULL CHECK (json_valid(waits))
);

CREATE TABLE "space_progress" (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    published INTEGER NOT NULL DEFAULT 0
    CHECK(published IN (0, 1)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_priority" (
    space_id TEXT PRIMARY KEY,
    priority INTEGER NOT NULL CHECK(priority BETWEEN 0 AND 100),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_blockers" (
    space_id TEXT NOT NULL REFERENCES space_progress(space_id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    step_key TEXT,
    step_name TEXT CHECK(step_key IS NULL OR step_name IS NULL),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, position)
);

CREATE TABLE blocker_dependency_removals (
    issue TEXT NOT NULL,
    blocker TEXT NOT NULL,
    started INTEGER NOT NULL DEFAULT 0 CHECK(started IN (0, 1)),
    PRIMARY KEY(issue, blocker)
);

CREATE TABLE blocker_dependency_writes (
    issue TEXT NOT NULL,
    blocker TEXT NOT NULL,
    PRIMARY KEY(issue, blocker)
);

CREATE TABLE "space_holds" (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    placed_by TEXT NOT NULL CHECK(placed_by IN ('user','agent')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id,name)
);

CREATE TABLE "conflicts_between_spaces" (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    other_id TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(workspace_id, other_id)
);

CREATE TABLE "cleanup_grace" (
    space_id TEXT PRIMARY KEY,
    claimed INTEGER NOT NULL CHECK(claimed IN (0, 1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "kept_branches" (
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    branch TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(repository_id, branch)
);

CREATE TABLE "checkpoint_numbers" (
    workspace_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "merges" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    method TEXT NOT NULL CHECK(method IN ('merge','rebase','squash')),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "changed_on_both_sides" (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE blocker_section_items (
    item TEXT PRIMARY KEY,
    pending INTEGER NOT NULL DEFAULT 1 CHECK(pending IN (0, 1))
);

CREATE TABLE removed_space_operations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    subject TEXT NOT NULL REFERENCES removed_spaces(space_id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    claim INTEGER REFERENCES claims(id) ON DELETE SET NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE INDEX checkpoints_expiry ON checkpoints(repository_id, expires_at);

CREATE INDEX removed_space_operations_subjects ON removed_space_operations(subject, kind);

CREATE INDEX removed_space_operations_ages ON removed_space_operations(created_at);
