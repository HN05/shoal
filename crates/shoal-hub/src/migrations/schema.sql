-- The schema the migrations of the hub schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-hub -E 'test(a_new_database_takes)'

CREATE TABLE hub_numbers (
    number INTEGER PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    space_id TEXT UNIQUE
, reserved INTEGER
    CHECK(reserved IS NULL OR space_id IS NULL));

CREATE TABLE hub_reserved_numbers (
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    number INTEGER NOT NULL,
    PRIMARY KEY(member_id, number)
);

CREATE TABLE hub_numbering (
    id INTEGER PRIMARY KEY CHECK(id = 1));

CREATE TABLE "hub_escalated_threads" (
    space_id TEXT NOT NULL,
    number INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY(space_id, number, created_at)
);

CREATE TABLE hub_forward_nonces (
    nonce TEXT PRIMARY KEY,
    expires_at INTEGER NOT NULL
);

CREATE TABLE hub_presence (
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    started_at INTEGER NOT NULL,
    ended_at INTEGER NOT NULL,
    PRIMARY KEY(member_id, started_at)
);

CREATE TABLE hub_kept_removed (
    space_id TEXT NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    keeps TEXT NOT NULL CHECK(keeps IN ('record','files')),
    PRIMARY KEY(space_id, member_id, keeps)
);

CREATE TABLE hub_alert_numbers (
    number INTEGER PRIMARY KEY,
    member_id TEXT NOT NULL,
    spare INTEGER NOT NULL CHECK(spare IN (0,1))
);

CREATE TABLE hub_numbering_spares (number INTEGER PRIMARY KEY);

CREATE TABLE "hub_known_tree" (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    tree TEXT NOT NULL CHECK (json_valid(tree))
);

CREATE TABLE "hub_outbox" (
    seq INTEGER PRIMARY KEY,
    call TEXT NOT NULL CHECK (json_valid(call)));

CREATE TABLE "hub_repositories" (
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    repository_id TEXT NOT NULL,
    summary TEXT NOT NULL CHECK (json_valid(summary)), number INTEGER REFERENCES hub_repository_numbers(number),
    PRIMARY KEY(member_id, repository_id)
);

CREATE TABLE "hub_shared_items" (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT CHECK (json_valid(value)),
    revision INTEGER NOT NULL,
    PRIMARY KEY(kind, key)
);

CREATE TABLE hub_freed_alert_numbers (
    number INTEGER PRIMARY KEY,
    freed_at INTEGER NOT NULL
);

CREATE TABLE hub_dark_busy (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id)
);

CREATE TABLE hub_issue_overlap_deliveries (
    url TEXT NOT NULL,
    first_id TEXT NOT NULL,
    second_id TEXT NOT NULL,
    recipient TEXT NOT NULL,
    PRIMARY KEY(url, first_id, second_id, recipient)
);

CREATE TABLE hub_dark_tried (
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    space_id TEXT NOT NULL,
    PRIMARY KEY (member_id, space_id)
);

CREATE TABLE "hub_ci_job_reruns" (
    run_url TEXT NOT NULL,
    job_id INTEGER NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(run_url, job_id)
);

CREATE TABLE "hub_issue_overlaps" (
    url TEXT NOT NULL,
    first_id TEXT NOT NULL,
    second_id TEXT NOT NULL,
    told INTEGER NOT NULL DEFAULT 0 CHECK(told IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(url, first_id, second_id)
);

CREATE TABLE "hub_identity" (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "hub_membership" (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    url TEXT,
    connect TEXT CHECK (json_valid(connect)),
    revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK((url IS NULL) <> (connect IS NULL))
);

CREATE TABLE "hub_kept_numbers" (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "hub_members" (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK(kind IN ('machine','device')),
    public_key TEXT NOT NULL UNIQUE,
    number INTEGER,
    battery INTEGER CHECK(battery IN (0,1)),
    availability TEXT NOT NULL DEFAULT 'auto'
        CHECK(availability IN ('auto','always_on','intermittent')),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "hub_dark_lags" (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "hub_value_fetches" (
    requester TEXT NOT NULL REFERENCES hub_members(id),
    machine TEXT NOT NULL REFERENCES hub_members(id),
    setting TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(requester, machine, setting)
);

CREATE TABLE "shared_items" (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT CHECK (json_valid(value)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(kind, key)
);

CREATE TABLE "hub_user_alerts" (
    member_id TEXT NOT NULL,
    id INTEGER NOT NULL,
    alert TEXT NOT NULL CHECK (json_valid(alert)),
    read_marked INTEGER NOT NULL DEFAULT 0 CHECK(read_marked IN (0,1)),
    deleted INTEGER NOT NULL DEFAULT 0 CHECK(deleted IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(member_id, id)
);

CREATE TABLE "hub_queue" (
    seq INTEGER PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    call TEXT NOT NULL CHECK (json_valid(call)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    expires_at INTEGER NOT NULL,
    delivering INTEGER NOT NULL DEFAULT 0 CHECK(delivering IN (0, 1))
);

CREATE TABLE "hub_spaces" (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "hub_space_copies" (
    space_id TEXT NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    handed_over INTEGER NOT NULL DEFAULT 0 CHECK(handed_over IN (0,1)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, member_id)
);

CREATE TABLE hub_member_operations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    subject TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    claim INTEGER REFERENCES claims(id) ON DELETE SET NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE hub_directory_operations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    subject TEXT NOT NULL REFERENCES hub_spaces(space_id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    claim INTEGER REFERENCES claims(id) ON DELETE SET NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE hub_machine_operations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    subject TEXT NOT NULL REFERENCES hub_members(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    claim INTEGER REFERENCES claims(id) ON DELETE SET NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE hub_pool (
    space_id TEXT PRIMARY KEY,
    -- The space's number, which the pool holds from the hub's sequence.
    number INTEGER NOT NULL UNIQUE,
    -- The machine that claimed it and has yet to confirm that it recorded
    -- the space.
    granted_to TEXT REFERENCES hub_members(id),
    granted_at INTEGER,
    task TEXT NOT NULL CHECK (json_valid(task)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK ((granted_to IS NULL) = (granted_at IS NULL))
);

CREATE TABLE hub_pool_receipts (
    space_id TEXT NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    PRIMARY KEY(space_id, member_id)
);

CREATE TABLE hub_numbering_spent (number INTEGER PRIMARY KEY);

CREATE TABLE hub_revisions (revision INTEGER PRIMARY KEY AUTOINCREMENT);

CREATE TABLE "hub_space_claims" (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE hub_repository_numbers (
    number INTEGER PRIMARY KEY,
    origin TEXT UNIQUE,
    member_id TEXT REFERENCES hub_members(id),
    repository_id TEXT,
    UNIQUE(member_id, repository_id),
    CHECK((origin IS NULL) = (member_id IS NOT NULL AND repository_id IS NOT NULL))
);

CREATE TABLE hub_pool_jobs (
    space_id TEXT PRIMARY KEY REFERENCES hub_pool(space_id) ON DELETE CASCADE,
    origin TEXT NOT NULL,
    handle TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    UNIQUE(origin, handle)
);

CREATE TABLE hub_pool_gone_jobs (
    origin TEXT NOT NULL,
    handle TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(origin, handle)
);

CREATE TABLE "hub_pool_claims" (
    space_id TEXT PRIMARY KEY,
    step TEXT NOT NULL CHECK(step IN ('bidding','claimed','recorded','queued')),
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE
);

CREATE INDEX hub_numbers_member ON hub_numbers(member_id);

CREATE INDEX hub_alert_numbers_member ON hub_alert_numbers(member_id, spare);

CREATE INDEX hub_dark_busy_member ON hub_dark_busy(member_id);

CREATE UNIQUE INDEX hub_numbers_reserved ON hub_numbers(member_id, reserved)
    WHERE reserved IS NOT NULL;

CREATE INDEX hub_forward_nonces_expiry ON hub_forward_nonces(expires_at);

CREATE INDEX hub_presence_ended ON hub_presence(ended_at);

CREATE INDEX hub_freed_alert_numbers_freed ON hub_freed_alert_numbers(freed_at);

CREATE UNIQUE INDEX hub_member_numbers ON hub_members(number);

CREATE INDEX hub_dark_lags_member ON hub_dark_lags(member_id);

CREATE UNIQUE INDEX hub_shared_items_revision ON hub_shared_items(revision);

CREATE INDEX hub_queue_member ON hub_queue(member_id, seq);

CREATE INDEX hub_queue_expiry ON hub_queue(expires_at);

CREATE INDEX hub_spaces_member ON hub_spaces(member_id);

CREATE INDEX hub_member_operations_subjects ON hub_member_operations(subject, kind);

CREATE INDEX hub_member_operations_ages ON hub_member_operations(created_at);

CREATE INDEX hub_directory_operations_subjects ON hub_directory_operations(subject, kind);

CREATE INDEX hub_directory_operations_ages ON hub_directory_operations(created_at);

CREATE INDEX hub_machine_operations_subjects ON hub_machine_operations(subject, kind);

CREATE INDEX hub_machine_operations_ages ON hub_machine_operations(created_at);

CREATE INDEX hub_pool_granted_to ON hub_pool(granted_to);
