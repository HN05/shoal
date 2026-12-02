-- The schema the migrations of the hub schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-hub -E 'test(a_new_database_takes)'

CREATE TABLE hub_identity (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    private_key BLOB NOT NULL
);

CREATE TABLE hub_members (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK(kind IN ('machine','device')),
    name TEXT NOT NULL,
    public_key TEXT NOT NULL UNIQUE,
    joined_at INTEGER NOT NULL,
    version TEXT,
    last_seen INTEGER,
    revoked_at INTEGER
, battery INTEGER CHECK(battery IN (0,1)), availability TEXT NOT NULL DEFAULT 'auto'
    CHECK(availability IN ('auto','always_on','intermittent')), present_since INTEGER, drop_alerted INTEGER, dark_at INTEGER, number INTEGER, takeover_after_minutes INTEGER);

CREATE TABLE hub_space_claims (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id)
);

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

CREATE TABLE hub_kept_numbers (
    space_id TEXT PRIMARY KEY,
    number INTEGER NOT NULL
);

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

CREATE TABLE hub_move_fences (
    ticket TEXT PRIMARY KEY,
    settled_at INTEGER NOT NULL
);

CREATE TABLE hub_takeovers (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id));

CREATE TABLE "hub_dark_lags" (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    since INTEGER
);

CREATE TABLE hub_value_fetches (
    requester TEXT NOT NULL REFERENCES hub_members(id),
    machine TEXT NOT NULL REFERENCES hub_members(id),
    setting TEXT NOT NULL,
    first_at INTEGER NOT NULL,
    last_at INTEGER NOT NULL,
    PRIMARY KEY(requester, machine, setting)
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

CREATE TABLE "hub_membership" (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    member_id TEXT NOT NULL,
    name TEXT NOT NULL,
    private_key BLOB NOT NULL,
    hub_key TEXT NOT NULL,
    url TEXT,
    connect TEXT CHECK (json_valid(connect)),
    joined_at INTEGER NOT NULL,
    revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0,1)), number INTEGER NOT NULL DEFAULT 0, name_link INTEGER, name_revision INTEGER NOT NULL DEFAULT 0,
    CHECK((url IS NULL) <> (connect IS NULL))
);

CREATE TABLE "hub_outbox" (
    seq INTEGER PRIMARY KEY,
    call TEXT NOT NULL CHECK (json_valid(call)));

CREATE TABLE "hub_packages" (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    built_at INTEGER NOT NULL,
    size INTEGER NOT NULL,
    kept_at INTEGER NOT NULL
, start TEXT CHECK (json_valid(start)), within TEXT, handed_over INTEGER NOT NULL DEFAULT 0
    CHECK(handed_over IN (0,1)));

CREATE TABLE "hub_queue" (
    seq INTEGER PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    sender_id TEXT NOT NULL,
    sender_space TEXT,
    call TEXT NOT NULL CHECK (json_valid(call)),
    summary TEXT NOT NULL,
    queued_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    delivering INTEGER NOT NULL DEFAULT 0 CHECK(delivering IN (0, 1))
);

CREATE TABLE "hub_repositories" (
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    repository_id TEXT NOT NULL,
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    PRIMARY KEY(member_id, repository_id)
);

CREATE TABLE "hub_shared_items" (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT CHECK (json_valid(value)),
    revision INTEGER NOT NULL,
    PRIMARY KEY(kind, key)
);

CREATE TABLE "hub_space_copies" (
    space_id TEXT NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    number INTEGER NOT NULL,
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    since INTEGER NOT NULL,
    handed_over INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(space_id, member_id)
);

CREATE TABLE "hub_spaces" (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    number INTEGER NOT NULL,
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    reported_at INTEGER NOT NULL
);

CREATE TABLE "hub_user_alerts" (
    member_id TEXT NOT NULL,
    id INTEGER NOT NULL,
    alert TEXT NOT NULL CHECK (json_valid(alert)), read_marked INTEGER NOT NULL DEFAULT 0
    CHECK(read_marked IN (0,1)), deleted INTEGER NOT NULL DEFAULT 0
    CHECK(deleted IN (0,1)), seq INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(member_id, id)
);

CREATE TABLE "shared_items" (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    hub_key TEXT NOT NULL,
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

CREATE TABLE hub_issue_overlaps (
    url TEXT NOT NULL,
    first_id TEXT NOT NULL,
    second_id TEXT NOT NULL,
    told INTEGER NOT NULL DEFAULT 0 CHECK(told IN (0,1)),
    attempted_at INTEGER NOT NULL,
    attempt INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(url, first_id, second_id)
);

CREATE TABLE hub_issue_overlap_deliveries (
    url TEXT NOT NULL,
    first_id TEXT NOT NULL,
    second_id TEXT NOT NULL,
    recipient TEXT NOT NULL,
    PRIMARY KEY(url, first_id, second_id, recipient)
);

CREATE TABLE "hub_package_states" (
    space_id TEXT PRIMARY KEY,
    sent TEXT,
    tried_at INTEGER,
    unsent_since INTEGER,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE hub_dark_tried (
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    space_id TEXT NOT NULL,
    PRIMARY KEY (member_id, space_id)
);

CREATE TABLE hub_pool (
    space_id TEXT PRIMARY KEY,
    holder TEXT NOT NULL REFERENCES hub_members(id),
    pinned TEXT REFERENCES hub_members(id),
    claimed_by TEXT REFERENCES hub_members(id),
    claimed_at INTEGER,
    pooled_at INTEGER NOT NULL,
    -- Its holder removed it, or cancelled its launch, after another
    -- machine claimed it, which that machine then ends.
    withdrawn INTEGER NOT NULL DEFAULT 0 CHECK(withdrawn IN (0,1)),
    -- Its claimer started it; the row stays until its holder retires its
    -- record, so the holder never starts it too.
    ended INTEGER NOT NULL DEFAULT 0 CHECK(ended IN (0,1)),
    task TEXT NOT NULL CHECK (json_valid(task)),
    CHECK ((claimed_by IS NULL) = (claimed_at IS NULL))
);

CREATE TABLE hub_pool_steps (
    space_id TEXT PRIMARY KEY,
    step TEXT NOT NULL CHECK(step IN ('claiming','claimed','returning','retired'))
);

CREATE TABLE "hub_ci_job_reruns" (
    run_url TEXT NOT NULL,
    job_id INTEGER NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(run_url, job_id)
);

CREATE INDEX hub_numbers_member ON hub_numbers(member_id);

CREATE INDEX hub_takeovers_member ON hub_takeovers(member_id);

CREATE INDEX hub_alert_numbers_member ON hub_alert_numbers(member_id, spare);

CREATE INDEX hub_packages_member ON hub_packages(member_id);

CREATE INDEX hub_queue_member ON hub_queue(member_id, seq);

CREATE INDEX hub_spaces_member ON hub_spaces(member_id);

CREATE UNIQUE INDEX hub_member_numbers ON hub_members(number);

CREATE INDEX hub_dark_lags_member ON hub_dark_lags(member_id);

CREATE INDEX hub_dark_busy_member ON hub_dark_busy(member_id);

CREATE UNIQUE INDEX hub_numbers_reserved ON hub_numbers(member_id, reserved)
    WHERE reserved IS NOT NULL;

CREATE INDEX hub_pool_claimed_by ON hub_pool(claimed_by);

CREATE INDEX hub_forward_nonces_expiry ON hub_forward_nonces(expires_at);

CREATE INDEX hub_move_fences_settled ON hub_move_fences(settled_at);

CREATE INDEX hub_presence_ended ON hub_presence(ended_at);

CREATE INDEX hub_freed_alert_numbers_freed ON hub_freed_alert_numbers(freed_at);

CREATE VIEW hub_held_numbers AS
    SELECT member_id, number, NULL AS space_id FROM hub_reserved_numbers
    UNION ALL SELECT member_id, number, space_id FROM hub_space_copies;

CREATE TRIGGER hub_packages_ended AFTER DELETE ON hub_spaces BEGIN
    DELETE FROM hub_packages
        WHERE space_id=OLD.space_id AND member_id=OLD.member_id;
END;

CREATE TRIGGER hub_packages_handed_over AFTER UPDATE OF member_id ON hub_spaces
    WHEN OLD.member_id <> NEW.member_id BEGIN
    DELETE FROM hub_packages
        WHERE space_id=OLD.space_id AND member_id=OLD.member_id;
END;
