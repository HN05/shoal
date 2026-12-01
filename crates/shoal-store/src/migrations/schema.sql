-- The schema the migrations in migrations.rs make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-store -E 'test(a_new_database_takes)'

CREATE TABLE repositories (
            id TEXT PRIMARY KEY, path TEXT NOT NULL UNIQUE, source TEXT NOT NULL, last_used INTEGER NOT NULL
        , name TEXT, workspaces_dir TEXT, contribution INTEGER NOT NULL DEFAULT 0 CHECK(contribution IN (0,1)), shared_url TEXT);

CREATE TABLE ports (
            workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
            name TEXT NOT NULL, port INTEGER NOT NULL UNIQUE CHECK(port BETWEEN 1 AND 65535),
            env_var TEXT NOT NULL, reason TEXT, PRIMARY KEY(workspace_id, name), UNIQUE(workspace_id, env_var)
        );

CREATE TABLE resource_leases (
            id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
            scope TEXT NOT NULL, pool TEXT NOT NULL, name TEXT NOT NULL, resource TEXT NOT NULL,
            reason TEXT, created_at INTEGER NOT NULL, mode TEXT NOT NULL DEFAULT 'permit' CHECK(mode IN ('permit','read','write')), acquirer TEXT NOT NULL DEFAULT 'user'
    CHECK(acquirer IN ('user','agent','demo')), acquirer_id TEXT
    CHECK((acquirer='user') = (acquirer_id IS NULL)), UNIQUE(workspace_id,pool,name),
            FOREIGN KEY(scope,pool) REFERENCES resource_pools(scope,name)
        );

CREATE TABLE repository_resource_leases (
            lease_id TEXT PRIMARY KEY REFERENCES resource_leases(id) ON DELETE CASCADE,
            repository_id TEXT NOT NULL REFERENCES repositories(id), path TEXT NOT NULL
        );

CREATE TABLE checkpoint_numbers (
    workspace_id TEXT PRIMARY KEY,
    last INTEGER NOT NULL
);

CREATE TABLE kept_branches (
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    branch TEXT NOT NULL,
    head TEXT NOT NULL,
    kept_at INTEGER NOT NULL,
    PRIMARY KEY(repository_id, branch)
);

CREATE TABLE forge_hosts (
    host TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    scheme TEXT NOT NULL
);

CREATE TABLE contribution_grace (
    repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
    cleanup_at INTEGER NOT NULL,
    claimed INTEGER NOT NULL CHECK(claimed IN (0, 1))
);

CREATE TABLE execution_upstream_resets (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    resets_at INTEGER NOT NULL
);

CREATE TABLE execution_unretried_turns (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE
, failure TEXT NOT NULL DEFAULT 'other');

CREATE TABLE ci_passed_jobs (
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    handle TEXT NOT NULL,
    PRIMARY KEY(repository_id, handle)
);

CREATE TABLE "runners" (
    repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
    forge_repository TEXT NOT NULL,
    forge_id INTEGER,
    uuid TEXT,
    token TEXT,
    CHECK((forge_id IS NULL) = (uuid IS NULL) AND (uuid IS NULL) = (token IS NULL))
);

CREATE TABLE merges (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    default_branch TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    workspace TEXT NOT NULL,
    branch TEXT NOT NULL,
    source_commit TEXT NOT NULL,
    previous_commit TEXT NOT NULL,
    result_commit TEXT NOT NULL,
    merged_at INTEGER NOT NULL
, method TEXT NOT NULL DEFAULT 'merge'
    CHECK(method IN ('merge','rebase','squash')));

CREATE TABLE journal_pruned (id INTEGER NOT NULL);

CREATE TABLE "workspace_renames" (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    branch TEXT NOT NULL
, kind TEXT NOT NULL DEFAULT 'rename'
    CHECK(kind IN ('rename','create','pull_head')));

CREATE TABLE started_launches (
    entry_id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    started_at INTEGER NOT NULL
);

CREATE TABLE agent_stops (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    reason TEXT NOT NULL,
    resumes_when TEXT NOT NULL,
    turn INTEGER);

CREATE TABLE issue_assignments (
    url TEXT NOT NULL,
    login TEXT NOT NULL COLLATE NOCASE,
    PRIMARY KEY(url, login)
);

CREATE TABLE removed_space_files (
    space_id TEXT PRIMARY KEY,
    chat INTEGER NOT NULL CHECK(chat IN (0,1)),
    expires_at INTEGER NOT NULL
);

CREATE TABLE space_holds (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    reason TEXT,
    created_at INTEGER NOT NULL,
    placed_by TEXT NOT NULL CHECK(placed_by IN ('user','agent')),
    PRIMARY KEY(space_id,name)
);

CREATE TABLE space_scopes (
    token TEXT PRIMARY KEY,
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE
, agent INTEGER NOT NULL DEFAULT 0);

CREATE TABLE trigger_states (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    paused INTEGER NOT NULL DEFAULT 0 CHECK(paused IN (0,1)),
    created_at INTEGER NOT NULL,
    counted_from INTEGER NOT NULL,
    last_fired_at INTEGER,
    PRIMARY KEY(scope, name)
);

CREATE TABLE trigger_keys (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    key TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    PRIMARY KEY(scope, name, key)
);

CREATE TABLE container_projects (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    project TEXT NOT NULL UNIQUE,
    runtime TEXT NOT NULL CHECK(runtime IN ('docker','podman')),
    compose TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('starting','running','stopped','failed')),
    acquirer TEXT NOT NULL CHECK(acquirer IN ('user','agent','demo')),
    acquirer_id TEXT CHECK((acquirer='user') = (acquirer_id IS NULL)),
    for_agent INTEGER NOT NULL DEFAULT 0 CHECK(for_agent IN (0,1)),
    reason TEXT,
    error TEXT
);

CREATE TABLE agent_assigned_issues (url TEXT PRIMARY KEY);

CREATE TABLE execution_subagents (
    execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
    agent_id TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    starts INTEGER NOT NULL DEFAULT 0,
    stops INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (execution_id, agent_id)
);

CREATE TABLE execution_subagent_requests (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    at INTEGER NOT NULL
);

CREATE TABLE reply_times (
    id INTEGER PRIMARY KEY,
    space_id TEXT NOT NULL,
    seconds INTEGER NOT NULL
);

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

CREATE TABLE removal_directories (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    identity TEXT NOT NULL
);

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

CREATE TABLE app_entries (
    app TEXT NOT NULL,
    scope TEXT NOT NULL CHECK(scope IN ('shared', 'device')),
    device TEXT NOT NULL DEFAULT '' CHECK(scope = 'device' OR device = ''),
    key TEXT NOT NULL,
    content_type TEXT NOT NULL,
    bytes BLOB NOT NULL,
    revision INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(app, scope, device, key)
);

CREATE TABLE app_revisions (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    revision INTEGER NOT NULL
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

CREATE TABLE ci_job_reruns (
    run_url TEXT NOT NULL,
    job_id INTEGER NOT NULL,
    job_name TEXT NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    stopped_at INTEGER NOT NULL, cut_off_by TEXT,
    PRIMARY KEY(run_url, job_id)
);

CREATE TABLE thread_holders (
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,
    PRIMARY KEY(thread_id, space_id)
);

CREATE TABLE thread_links (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    PRIMARY KEY(space_id, thread_id)
);

CREATE TABLE hub_move_fences (
    ticket TEXT PRIMARY KEY,
    settled_at INTEGER NOT NULL
);

CREATE TABLE moved_parents (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    parent_id TEXT NOT NULL
);

CREATE TABLE thread_code (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    post_id INTEGER NOT NULL REFERENCES thread_posts(id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,
    space_name TEXT NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    commit_id TEXT,
    path TEXT NOT NULL,
    start INTEGER,
    end INTEGER,
    blob TEXT,
    snippet TEXT,
    latest_path TEXT NOT NULL,
    latest_start INTEGER,
    latest_end INTEGER,
    latest_blob TEXT,
    state TEXT NOT NULL CHECK(state IN ('unchanged','changed','outdated')),
    CHECK((start IS NULL) = (end IS NULL)
        AND (latest_start IS NULL) = (latest_end IS NULL)
        AND (start IS NULL) = (latest_start IS NULL))
);

CREATE TABLE hub_takeovers (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    taken_at INTEGER NOT NULL
);

CREATE TABLE space_change_numbers (
    space_id TEXT PRIMARY KEY,
    last INTEGER NOT NULL
);

CREATE TABLE space_change_bases (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    tree TEXT NOT NULL
);

CREATE TABLE space_change_commands (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    call TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    PRIMARY KEY(space_id, call)
);

CREATE TABLE space_edit_reports (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY(space_id, path)
);

CREATE TABLE space_current_thread (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE
);

CREATE TABLE thread_post_changes (
    post_id INTEGER NOT NULL REFERENCES thread_posts(id) ON DELETE CASCADE,
    change_id INTEGER NOT NULL REFERENCES space_changes(id) ON DELETE CASCADE,
    PRIMARY KEY(post_id, change_id)
);

CREATE TABLE review_reopens (
    review_id INTEGER NOT NULL REFERENCES reviews(id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE, reason TEXT,
    PRIMARY KEY(review_id, thread_id)
);

CREATE TABLE "hub_dark_lags" (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    since INTEGER
);

CREATE TABLE hub_ci_job_reruns (
    run_url TEXT NOT NULL,
    job_id INTEGER NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    job_name TEXT NOT NULL,
    cut_off_by TEXT NOT NULL,
    stopped_at INTEGER NOT NULL,
    PRIMARY KEY(run_url, job_id)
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

CREATE TABLE hub_alert_numbering (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    taken INTEGER NOT NULL,
    seen INTEGER NOT NULL
);

CREATE TABLE hub_unconfirmed_alerts (number INTEGER PRIMARY KEY);

CREATE TABLE hub_alert_numbers (
    number INTEGER PRIMARY KEY,
    member_id TEXT NOT NULL,
    spare INTEGER NOT NULL CHECK(spare IN (0,1))
);

CREATE TABLE machine_pause (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    paused_at INTEGER NOT NULL
);

CREATE TABLE applied_reports (
    id TEXT PRIMARY KEY,
    applied_at INTEGER NOT NULL DEFAULT (unixepoch())
) WITHOUT ROWID;

CREATE TABLE alert_attachments (
    alert_id INTEGER NOT NULL REFERENCES alerts(id) ON DELETE CASCADE ON UPDATE CASCADE,
    position INTEGER NOT NULL,
    path TEXT NOT NULL,
    PRIMARY KEY(alert_id, position)
);

CREATE TABLE hub_numbering_spares (number INTEGER PRIMARY KEY);

CREATE TABLE hub_alert_numbering_spares (number INTEGER PRIMARY KEY);

CREATE TABLE thread_post_files (
    post_id INTEGER NOT NULL REFERENCES thread_posts(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    file_id INTEGER NOT NULL,
    PRIMARY KEY(post_id, position)
);

CREATE TABLE space_blockers (
    space_id TEXT NOT NULL REFERENCES space_progress(space_id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    kind TEXT NOT NULL,
    target TEXT NOT NULL,
    name TEXT NOT NULL,
    reason TEXT NOT NULL,
    lookup_failed TEXT,
    step_key TEXT,
    step_name TEXT CHECK(step_key IS NULL OR step_name IS NULL),
    PRIMARY KEY(space_id, position)
);

CREATE TABLE "access_requests" (
    id TEXT PRIMARY KEY,
    space_id TEXT REFERENCES spaces(id) ON DELETE CASCADE,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    proposer_id TEXT,
    target_key TEXT NOT NULL,
    name TEXT NOT NULL,
    status TEXT NOT NULL,
    decider TEXT,
    gate TEXT,
    operation TEXT,
    record TEXT NOT NULL CHECK (json_valid(record)),
    active INTEGER NOT NULL DEFAULT 1 CHECK(active IN (0,1)),
    number INTEGER NOT NULL DEFAULT 0,
    space_number INTEGER NOT NULL DEFAULT 0,
    CHECK((space_id IS NULL) <> (repository_id IS NULL)),
    CHECK((repository_id IS NULL) = (proposer_id IS NULL))
);

CREATE TABLE "agent_handoffs" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    agent TEXT NOT NULL,
    session TEXT,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "changed_on_both_sides" (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    target TEXT NOT NULL,
    target_commit TEXT NOT NULL,
    head TEXT NOT NULL,
    files TEXT NOT NULL CHECK (json_valid(files))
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

CREATE TABLE "ci_jobs" (
    id TEXT PRIMARY KEY,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    workspace_id TEXT NOT NULL UNIQUE REFERENCES workspaces(id) ON DELETE CASCADE,
    execution_id TEXT,
    job TEXT NOT NULL CHECK (json_valid(job)),
    handle TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    launched_at INTEGER,
    peak_memory INTEGER,
    usage_recorded INTEGER NOT NULL DEFAULT 0 CHECK(usage_recorded IN (0,1)),
    runner_id INTEGER,
    cut_short INTEGER NOT NULL DEFAULT 0 CHECK(cut_short IN (0,1)),
    oom_killed INTEGER NOT NULL DEFAULT 0 CHECK(oom_killed IN (0,1))
, taken INTEGER NOT NULL DEFAULT 0 CHECK(taken IN (0,1)));

CREATE TABLE "demo_viewers" (
    execution_id TEXT PRIMARY KEY REFERENCES demos(execution_id) ON DELETE CASCADE,
    port INTEGER NOT NULL,
    process TEXT NOT NULL CHECK (json_valid(process)),
    serving INTEGER NOT NULL CHECK(serving IN (0,1))
);

CREATE TABLE "demos" (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    has_run INTEGER NOT NULL DEFAULT 0 CHECK(has_run IN (0,1)),
    UNIQUE(workspace_id,name)
);

CREATE TABLE "failed_launches" (
    id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL UNIQUE REFERENCES spaces(id) ON DELETE CASCADE,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    agent TEXT NOT NULL,
    issue_title TEXT,
    issue_labels TEXT CHECK (json_valid(issue_labels)),
    plan TEXT NOT NULL CHECK (json_valid(plan)),
    env TEXT NOT NULL CHECK (json_valid(env)),
    created_at INTEGER NOT NULL,
    mode TEXT,
    narrowing TEXT CHECK (json_valid(narrowing)),
    scope_space_id TEXT,
    priority INTEGER CHECK(priority BETWEEN 0 AND 100),
    source TEXT CHECK (json_valid(source)),
    error TEXT NOT NULL,
    failed_at INTEGER NOT NULL
);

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
    call TEXT NOT NULL CHECK (json_valid(call)),
    queued_at INTEGER NOT NULL
);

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

CREATE TABLE "merge_runs" (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    pr_url TEXT,
    remote_url TEXT CHECK((pr_url IS NULL) <> (remote_url IS NULL)),
    merge_commit TEXT NOT NULL,
    branch TEXT NOT NULL,
    merged_at INTEGER NOT NULL,
    looking INTEGER NOT NULL DEFAULT 1 CHECK(looking IN (0,1)),
    runs TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(runs)),
    ended INTEGER NOT NULL DEFAULT 0 CHECK(ended IN (0,1)),
    PRIMARY KEY(space_id,merge_commit)
);

CREATE TABLE "owned_places" (
            origin_host TEXT NOT NULL,
            server TEXT NOT NULL,
            origin_place TEXT NOT NULL,
            space_id TEXT NOT NULL,
            origin TEXT NOT NULL CHECK (json_valid(origin)), origin_instance TEXT,
            PRIMARY KEY (origin_host, server, origin_place)
        );

CREATE TABLE "pending_moves" (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    move_order TEXT NOT NULL CHECK (json_valid(move_order)),
    operation_id TEXT,
    created_at INTEGER NOT NULL
);

CREATE TABLE "removed_spaces" (
    space_id TEXT PRIMARY KEY,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    chat INTEGER NOT NULL CHECK(chat IN (0,1)),
    name TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
, chat_workspace_id TEXT, checkpoint_expires_at INTEGER);

CREATE TABLE "repository_agent_environments" (
    repository_id TEXT NOT NULL,
    environment TEXT NOT NULL CHECK (json_valid(environment)),
    PRIMARY KEY(repository_id, environment)
);

CREATE TABLE "repository_moves" (
    repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    destination TEXT NOT NULL,
    source_id TEXT NOT NULL,
    destination_id TEXT NOT NULL,
    states TEXT NOT NULL CHECK (json_valid(states)),
    switched INTEGER NOT NULL DEFAULT 0 CHECK(switched IN (0, 1))
);

CREATE TABLE "repository_removals" (
            repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
            directory_id TEXT,
            deleting_files INTEGER NOT NULL DEFAULT 0 CHECK(deleting_files IN (0,1))
        , workspace_paths TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(workspace_paths)));

CREATE TABLE "resource_pools" (
            scope TEXT NOT NULL, name TEXT NOT NULL, definition TEXT NOT NULL CHECK (json_valid(definition)), PRIMARY KEY(scope,name)
        );

CREATE TABLE "reviews" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    -- The JSON target: the workspace, or a PR and whether to post there.
    target TEXT NOT NULL CHECK (json_valid(target)),
    -- Who writes it, and the space that does.
    opener TEXT NOT NULL CHECK(opener IN ('shoal','user','space')),
    opener_id TEXT,
    -- The agent Shoal's reviewer runs.
    agent TEXT,
    -- The JSON model and effort asked for the agent, when any.
    model TEXT CHECK (json_valid(model)),
    reviewer TEXT,
    state TEXT NOT NULL
        CHECK(state IN ('queued','running','pending','finished','failed','cancelled')),
    failure TEXT CHECK(failure IN ('usage-limit','quota-exhausted','rate-limit',
        'authentication-failed','execution-failed','invalid-output','timed-out',
        'invalid-false-positives','not-submitted')),
    head TEXT,
    base TEXT,
    created_at INTEGER NOT NULL,
    started_at INTEGER,
    ended_at INTEGER,
    summary TEXT,
    verdict TEXT CHECK(verdict IN ('approve','comment','request_changes')),
    -- The JSON result of posting a PR review.
    posted TEXT CHECK (json_valid(posted)),
    -- The workspace whose process cancelled the review, whose agents are
    -- not told about it.
    cancelled_by TEXT,
    -- Whether protection stopped its run, so it waits for healthy readings
    -- before it runs again, through a daemon restart too.
    waits_for_recovery INTEGER NOT NULL DEFAULT 0,
    session TEXT, target_url TEXT,
    CHECK((state='failed') = (failure IS NOT NULL)),
    CHECK((opener='shoal') = (agent IS NOT NULL)),
    CHECK((opener='space') = (opener_id IS NOT NULL)),
    CHECK(opener='shoal' OR state IN ('pending','finished','cancelled'))
);

CREATE TABLE "run_usage" (
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('ci_job','command','seed_build')),
    key TEXT NOT NULL CHECK (json_valid(key)),
    ended_at INTEGER NOT NULL,
    peak_memory INTEGER NOT NULL,
    duration INTEGER,
    whole INTEGER NOT NULL CHECK(whole IN (0,1)),
    oom_killed INTEGER NOT NULL CHECK(oom_killed IN (0,1))
, family TEXT CHECK (json_valid(family)));

CREATE TABLE "session_cleanup" (
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL,
    name TEXT NOT NULL,
    owner TEXT NOT NULL CHECK (json_valid(owner))
, origin TEXT CHECK (json_valid(origin)));

CREATE TABLE "shared_items" (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    hub_key TEXT NOT NULL,
    value TEXT CHECK (json_valid(value)),
    revision INTEGER NOT NULL,
    PRIMARY KEY(kind, key)
);

CREATE TABLE "simulator_clean_requests" (
    id INTEGER PRIMARY KEY AUTOINCREMENT, request_id TEXT NOT NULL UNIQUE,
    workspace_id TEXT NOT NULL, status TEXT NOT NULL, record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "simulators"(
    id TEXT PRIMARY KEY, state TEXT NOT NULL, workspace_id TEXT, last_workspace_id TEXT,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "space_changes" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    space_name TEXT NOT NULL,
    number INTEGER NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    author TEXT NOT NULL CHECK(author IN ('agent','mixed','others')),
    kind TEXT NOT NULL CHECK(kind IN ('text','generated','binary','large')),
    made_at INTEGER NOT NULL,
    turn INTEGER,
    execution_id TEXT,
    thread_id INTEGER REFERENCES threads(id) ON DELETE CASCADE,
    commit_id TEXT,
    path TEXT NOT NULL,
    start INTEGER,
    end INTEGER,
    blob TEXT,
    size INTEGER,
    before_start INTEGER NOT NULL DEFAULT 0,
    removed TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(removed)),
    added TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(added)),
    removed_count INTEGER NOT NULL DEFAULT 0,
    added_count INTEGER NOT NULL DEFAULT 0,
    latest_path TEXT NOT NULL,
    latest_start INTEGER,
    latest_end INTEGER,
    latest_blob TEXT,
    state TEXT NOT NULL CHECK(state IN ('unchanged','changed','outdated')),
    UNIQUE(space_id, number),
    CHECK((start IS NULL) = (end IS NULL)
        AND (latest_start IS NULL) = (latest_end IS NULL)
        AND (start IS NULL) = (latest_start IS NULL))
);

CREATE TABLE "space_events" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    space_id TEXT,
    kind TEXT NOT NULL,
    bulk INTEGER NOT NULL CHECK(bulk IN (0,1)),
    repository_id TEXT,
    child_id TEXT,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "space_files" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    space TEXT NOT NULL,
    parent_id TEXT,
    repository_id TEXT,
    source TEXT NOT NULL,
    name TEXT NOT NULL,
    path TEXT NOT NULL UNIQUE,
    bytes INTEGER NOT NULL,
    created_at INTEGER NOT NULL
, attached_by TEXT CHECK (json_valid(attached_by)), title TEXT, root_dir TEXT, session TEXT CHECK (json_valid(session)));

CREATE TABLE "space_moves" (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    destination TEXT NOT NULL CHECK (json_valid(destination)),
    destination_kind TEXT NOT NULL,
    ticket TEXT NOT NULL,
    carrying TEXT NOT NULL CHECK (json_valid(carrying)),
    unsaved TEXT NOT NULL CHECK (json_valid(unsaved)),
    phase TEXT NOT NULL CHECK(phase IN ('packing','delivering','delivered')),
    checkpoints TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(checkpoints)),
    saved_before TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(saved_before)),
    created_at INTEGER NOT NULL,
    held_until INTEGER
);

CREATE TABLE "thread_posts" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    side TEXT CHECK(side IN ('opener','holder')),
    sender TEXT NOT NULL CHECK(sender IN ('user','space','shoal')),
    sender_id TEXT,
    sender_name TEXT,
    text TEXT NOT NULL,
    in_chat INTEGER NOT NULL DEFAULT 0 CHECK(in_chat IN (0,1)),
    forwards INTEGER NOT NULL DEFAULT 0 CHECK(forwards IN (0,1)),
    forwarded_to TEXT,
    alert_id INTEGER
, sender_number INTEGER, forwarded_name TEXT, forwarded_number INTEGER, ui TEXT CHECK (json_valid(ui)), answer TEXT CHECK (json_valid(answer)), alert_seq INTEGER);

CREATE TABLE "trigger_runs" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    at INTEGER NOT NULL,
    origin TEXT NOT NULL CHECK(origin IN ('source','manual')),
    outcome TEXT NOT NULL CHECK(outcome IN ('started','queued','skipped','duplicate','failed')),
    reason TEXT,
    space_id TEXT,
    queue_entry TEXT,
    launch TEXT CHECK (json_valid(launch))
, issue TEXT);

CREATE TABLE "waiting_preparations" (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    steps TEXT NOT NULL CHECK (json_valid(steps)),
    env TEXT CHECK (json_valid(env)),
    scope_space_id TEXT,
    for_agent INTEGER NOT NULL,
    waits TEXT NOT NULL CHECK (json_valid(waits))
);

CREATE TABLE "workspaces" (
    id TEXT PRIMARY KEY
        REFERENCES spaces(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    path TEXT NOT NULL UNIQUE,
    branch TEXT,
    state TEXT NOT NULL,
    error TEXT,
    base_commit TEXT,
    base_ref TEXT,
    git_dir TEXT,
    setup_finished INTEGER NOT NULL DEFAULT 0 CHECK(setup_finished IN (0,1)),
    observed_branch TEXT,
    base_workspace_id TEXT,
    active_at INTEGER,
    start_commit TEXT,
    made_for TEXT CHECK(made_for IS NULL OR start_commit IS NOT NULL)
        CHECK((branch IS NULL) <> (start_commit IS NULL)) CHECK (json_valid(made_for)),
    setup_skipped INTEGER NOT NULL DEFAULT 0 CHECK(setup_skipped IN (0,1)),
    copied_from TEXT,
    copied_from_checkpoint INTEGER,
    starting_checkpoint INTEGER,
    starting_index TEXT
, pending_plan TEXT
        CHECK(pending_plan IS NOT NULL OR (base_commit IS NOT NULL AND git_dir IS NOT NULL))
        CHECK(base_ref IS NULL OR base_commit IS NOT NULL) CHECK (json_valid(pending_plan)), lifecycle_generation INTEGER NOT NULL DEFAULT 0, pending_source TEXT, pending_checkpoint INTEGER, builds_on INTEGER
    CHECK(builds_on IS NULL OR branch IS NOT NULL));

CREATE TABLE alert_sequence (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    last INTEGER NOT NULL
);

CREATE TABLE hub_freed_alert_numbers (
    number INTEGER PRIMARY KEY,
    freed_at INTEGER NOT NULL
);

CREATE TABLE machine_caffeine (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    since INTEGER NOT NULL,
    level TEXT NOT NULL CHECK(level IN ('off','handover','finish','on')),
    until INTEGER
);

CREATE TABLE "spaces" (
    id TEXT PRIMARY KEY,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    number INTEGER UNIQUE,
    mode TEXT,
    narrowing TEXT CHECK (json_valid(narrowing)),
    created_at INTEGER NOT NULL DEFAULT 0,
    within_id TEXT REFERENCES workspaces(id),
    root_dir TEXT, disposable INTEGER NOT NULL DEFAULT 0
    CHECK(disposable IN (0,1)),
    CHECK(within_id IS NULL OR root_dir IS NULL)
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

CREATE TABLE conflicts_between_spaces (
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    other_id TEXT NOT NULL,
    head TEXT NOT NULL,
    other_head TEXT NOT NULL,
    branch TEXT NOT NULL,
    sensitive TEXT NOT NULL,
    PRIMARY KEY(workspace_id, other_id)
);

CREATE TABLE trigger_issues (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    unowned_since INTEGER NOT NULL,
    held_until INTEGER,
    PRIMARY KEY(scope, name, url)
);

CREATE TABLE moving_spaces (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    move_id TEXT NOT NULL REFERENCES space_moves(space_id) ON DELETE CASCADE,
    PRIMARY KEY(space_id, move_id)
);

CREATE TABLE "space_parents" (
    space_id TEXT PRIMARY KEY,
    parent_id TEXT NOT NULL,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_issue" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    error TEXT,
    title TEXT, assignee TEXT, linked_by TEXT,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "pr_cleanup" (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_items" (
    space_id TEXT NOT NULL,
    relation TEXT NOT NULL CHECK(relation IN ('opened','related')),
    kind TEXT NOT NULL CHECK(kind IN ('issue','pr','ci')),
    url TEXT NOT NULL,
    title TEXT,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY(space_id,relation,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "pr_activity" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)), state TEXT,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_item_activity" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)), state TEXT,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_review" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    kind TEXT CHECK(kind IN ('issue','pr')),
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY(space_id,url),
    CHECK((url='') = (kind IS NULL)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "pending_updates" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    updates TEXT NOT NULL CHECK (json_valid(updates)),
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "cleanup_grace" (
    space_id TEXT PRIMARY KEY,
    cleanup_at INTEGER NOT NULL,
    claimed INTEGER NOT NULL CHECK(claimed IN (0, 1)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_agent_state" (
    space_id TEXT PRIMARY KEY,
    state TEXT NOT NULL CHECK(state IN ('working','waiting','idle')),
    execution_id TEXT REFERENCES executions(id) ON DELETE CASCADE,
    since INTEGER NOT NULL,
    prompt_cache_expires_at INTEGER
, turn INTEGER NOT NULL DEFAULT 0, interrupted INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_progress" (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    updated_at INTEGER NOT NULL,
    published_at INTEGER,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_conversions" (
    space_id TEXT PRIMARY KEY,
    target TEXT NOT NULL,
    preparation TEXT,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_completion" (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    cause TEXT NOT NULL DEFAULT 'manual'
, error TEXT,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_turns" (
    space_id TEXT PRIMARY KEY,
    turn INTEGER NOT NULL,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_priority" (
    space_id TEXT PRIMARY KEY,
    priority INTEGER NOT NULL CHECK(priority BETWEEN 0 AND 100),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_sleep" (
    space_id TEXT PRIMARY KEY,
    sleep TEXT NOT NULL CHECK(sleep IN ('turn','permanent')),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_pr_titles" (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    title TEXT NOT NULL,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_turn_retries" (
    space_id TEXT PRIMARY KEY,
    execution_id TEXT NOT NULL,
    failure TEXT NOT NULL CHECK(failure IN ('rate_limited','overloaded','server_error')),
    attempt INTEGER NOT NULL CHECK(attempt > 0),
    due_at INTEGER NOT NULL,
    delivered INTEGER NOT NULL CHECK(delivered IN (0,1))
, resets_at INTEGER,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "gate_sessions" (
    space_id TEXT NOT NULL,
    subject TEXT NOT NULL,
    agent TEXT NOT NULL,
    -- The JSON rules the session's opening gave it.
    rules TEXT NOT NULL CHECK (json_valid(rules)),
    session TEXT NOT NULL,
    seen TEXT,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(space_id, subject),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "gate_verdicts" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    action TEXT NOT NULL,
    verdict TEXT NOT NULL CHECK(verdict IN ('allow','deny','escalate','failed')),
    reason TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "executions" (
            id TEXT PRIMARY KEY, space_id TEXT NOT NULL, state TEXT NOT NULL
        , wrapper TEXT CHECK (json_valid(wrapper)), child TEXT CHECK (json_valid(child)), group_id INTEGER, scope_token TEXT, origin TEXT CHECK (json_valid(origin)), agent TEXT, agent_execution TEXT, model TEXT, effort TEXT, mode TEXT, narrowing TEXT CHECK (json_valid(narrowing)), origin_host TEXT, origin_place TEXT, origin_instance TEXT,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "agent_queue" (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL CHECK(kind IN ('launch','restore','job')),
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    agent TEXT NOT NULL,
    issue_title TEXT,
    plan TEXT CHECK (json_valid(plan)),
    env TEXT CHECK (json_valid(env)),
    execution_id TEXT UNIQUE,
    state TEXT NOT NULL CHECK(state IN ('queued','starting')),
    created_at INTEGER NOT NULL,
    seen_at INTEGER,
    space_id TEXT,
    base_branch TEXT,
    automatic INTEGER NOT NULL DEFAULT 0 CHECK(automatic IN (0,1)),
    job TEXT CHECK (json_valid(job)),
    handle TEXT,
    mode TEXT,
    narrowing TEXT CHECK (json_valid(narrowing)),
    scope_space_id TEXT,
    priority INTEGER CHECK(priority BETWEEN 0 AND 100),
    stop_reason TEXT,
    wakes_when TEXT,
    issue_labels TEXT CHECK (json_valid(issue_labels)),
    source TEXT CHECK (json_valid(source)),
    starts_at_once INTEGER NOT NULL DEFAULT 0,
    launch_scope_id TEXT GENERATED ALWAYS AS (iif(space_id IS NULL, scope_space_id, NULL))
        VIRTUAL,
    CHECK(CASE kind
        WHEN 'launch' THEN plan IS NOT NULL AND env IS NOT NULL AND execution_id IS NULL
            AND job IS NULL AND handle IS NULL
        WHEN 'restore' THEN plan IS NULL AND execution_id IS NOT NULL AND space_id IS NOT NULL
            AND job IS NULL AND handle IS NULL
        ELSE plan IS NULL AND env IS NULL AND execution_id IS NULL AND job IS NOT NULL
            AND handle IS NOT NULL
    END),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(launch_scope_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "agent_restarts" (
    space_id TEXT PRIMARY KEY,
    restart TEXT NOT NULL CHECK (json_valid(restart)),
    asked_by TEXT,
    recorded_at INTEGER NOT NULL,
    generation TEXT NOT NULL,
    execution TEXT NOT NULL,
    begun INTEGER NOT NULL DEFAULT 0 CHECK(begun IN (0,1)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_wake_timers" (
    space_id TEXT PRIMARY KEY,
    due_at INTEGER NOT NULL,
    message TEXT,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "space_engagement" (
    space_id TEXT PRIMARY KEY,
    interacted_at INTEGER,
    turn_ended_at INTEGER,
    previous_turn_ended_at INTEGER,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "agent_oom_kills" (
    space_id TEXT PRIMARY KEY,
    kills INTEGER NOT NULL CHECK(kills > 0),
    killed_at INTEGER NOT NULL,
    execution_id TEXT NOT NULL,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
) WITHOUT ROWID;

CREATE TABLE "hub_package_states" (
    space_id TEXT PRIMARY KEY,
    sent TEXT,
    tried_at INTEGER,
    unsent_since INTEGER,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE claims (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    mode TEXT NOT NULL CHECK(mode IN ('shared', 'exclusive')),
    daemon_run TEXT NOT NULL
);

CREATE TABLE claim_subjects (
    claim INTEGER NOT NULL REFERENCES claims(id) ON DELETE CASCADE,
    subject TEXT NOT NULL,
    PRIMARY KEY (claim, subject)
);

CREATE TABLE hub_dark_tried (
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    space_id TEXT NOT NULL,
    PRIMARY KEY (member_id, space_id)
);

CREATE TABLE review_answered_posts (
    post_id INTEGER PRIMARY KEY,
    thread_id INTEGER NOT NULL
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

CREATE TABLE "agent_queue_blockers" (
    entry_id TEXT NOT NULL REFERENCES agent_queue(id) ON DELETE CASCADE,
    kind TEXT NOT NULL
        CHECK(kind IN ('space','launch','issue','pr','ci_run','setup','placement')),
    target TEXT NOT NULL,
    PRIMARY KEY(entry_id, kind, target)
);

CREATE TABLE "alerts" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    created_at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    sender TEXT NOT NULL CHECK(sender IN ('user','space','shoal')),
    recipient_id TEXT NOT NULL,
    space TEXT,
    space_id TEXT,
    subject TEXT,
    message TEXT NOT NULL,
    wakes INTEGER NOT NULL DEFAULT 1 CHECK(wakes IN (0,1)),
    for_user INTEGER NOT NULL DEFAULT 0 CHECK(for_user IN (0,1)),
    read INTEGER NOT NULL DEFAULT 0 CHECK(read IN (0,1)),
    in_chat INTEGER NOT NULL DEFAULT 0 CHECK(in_chat IN (0,1)),
    relayed_files TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(relayed_files)),
    seq INTEGER,
    CHECK(sender <> 'space' OR space_id IS NOT NULL),
    FOREIGN KEY(recipient_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE "threads" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    space_number INTEGER,
    number INTEGER NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    opener TEXT NOT NULL CHECK(opener IN ('user','space','shoal')),
    holder_id TEXT NOT NULL,
    outcome TEXT,
    resolved_by TEXT CHECK(resolved_by IN ('user','space','shoal')),
    resolver_id TEXT,
    resolved_at INTEGER,
    severity TEXT CHECK(severity IN ('blocker','should-fix','nit')),
    review_id INTEGER,
    holder_name TEXT,
    holder_number INTEGER,
    held INTEGER NOT NULL DEFAULT 0 CHECK(held IN (0,1)),
    opener_id TEXT,
    opener_name TEXT,
    opener_number INTEGER,
    cause TEXT,
    outcome_details TEXT CHECK (json_valid(outcome_details)),
    CHECK((outcome IS NULL) = (resolved_by IS NULL)
        AND (outcome IS NULL) = (resolved_at IS NULL))
);

CREATE UNIQUE INDEX repository_names ON repositories(name) WHERE name IS NOT NULL;

CREATE INDEX resource_lease_pool ON resource_leases(scope,pool);

CREATE INDEX repository_resource_owner ON repository_resource_leases(repository_id);

CREATE INDEX merges_by_branch ON merges(repository_id, branch);

CREATE INDEX space_scopes_space ON space_scopes(space_id);

CREATE INDEX resource_lease_acquirers ON resource_leases(acquirer_id)
    WHERE acquirer_id IS NOT NULL;

CREATE INDEX reply_times_space ON reply_times(space_id, id);

CREATE INDEX hub_numbers_member ON hub_numbers(member_id);

CREATE INDEX thread_code_post ON thread_code(post_id);

CREATE INDEX thread_code_space ON thread_code(space_id);

CREATE INDEX thread_code_repository ON thread_code(repository_id);

CREATE INDEX hub_takeovers_member ON hub_takeovers(member_id);

CREATE INDEX space_current_thread_thread ON space_current_thread(thread_id);

CREATE INDEX thread_post_changes_change ON thread_post_changes(change_id);

CREATE INDEX hub_alert_numbers_member ON hub_alert_numbers(member_id, spare);

CREATE INDEX alert_attachments_path ON alert_attachments(path);

CREATE INDEX thread_post_files_file ON thread_post_files(file_id);

CREATE UNIQUE INDEX access_request_name
    ON access_requests(space_id,target_key,name) WHERE active=1;

CREATE INDEX access_request_target ON access_requests(space_id,target_key);

CREATE UNIQUE INDEX access_request_number ON access_requests(space_number, number);

CREATE INDEX access_request_repository ON access_requests(repository_id);

CREATE INDEX access_request_decider ON access_requests(decider) WHERE decider IS NOT NULL;

CREATE INDEX access_request_proposer ON access_requests(proposer_id)
    WHERE proposer_id IS NOT NULL;

CREATE INDEX agent_handoffs_space ON agent_handoffs(space_id, session);

CREATE INDEX hub_packages_member ON hub_packages(member_id);

CREATE INDEX hub_queue_member ON hub_queue(member_id, seq);

CREATE INDEX hub_spaces_member ON hub_spaces(member_id);

CREATE INDEX reviews_workspace ON reviews(workspace_id, id);

CREATE UNIQUE INDEX reviews_active ON reviews(workspace_id)
    WHERE state IN ('queued','running');

CREATE UNIQUE INDEX reviews_pending ON reviews(workspace_id, opener, COALESCE(opener_id, ''))
    WHERE state='pending';

CREATE INDEX run_usage_runs ON run_usage(repository_id, kind, key, ended_at);

CREATE INDEX run_usage_families ON run_usage(repository_id, family, ended_at);

CREATE INDEX clean_requests_workspace ON simulator_clean_requests(workspace_id,id);

CREATE INDEX simulators_effective_owner ON simulators(coalesce(workspace_id, last_workspace_id), id);

CREATE INDEX space_changes_thread ON space_changes(thread_id);

CREATE INDEX space_changes_repository ON space_changes(repository_id);

CREATE INDEX space_events_space ON space_events(space_id, bulk, id);

CREATE INDEX space_events_kind ON space_events(space_id, kind, id);

CREATE INDEX space_events_child ON space_events(child_id) WHERE child_id IS NOT NULL;

CREATE INDEX space_events_agents ON space_events(created_at)
    WHERE kind IN ('agent_started','agent_stopped','agent_exited');

CREATE INDEX space_files_space ON space_files(space_id, id);

CREATE INDEX thread_posts_thread ON thread_posts(thread_id, id);

CREATE INDEX trigger_runs_by_trigger ON trigger_runs(scope, name, id);

CREATE INDEX workspaces_base ON workspaces(base_workspace_id);

CREATE UNIQUE INDEX hub_member_numbers ON hub_members(number);

CREATE INDEX spaces_repository ON spaces(repository_id);

CREATE INDEX spaces_within ON spaces(within_id);

CREATE INDEX hub_dark_lags_member ON hub_dark_lags(member_id);

CREATE INDEX hub_dark_busy_member ON hub_dark_busy(member_id);

CREATE UNIQUE INDEX hub_numbers_reserved ON hub_numbers(member_id, reserved)
    WHERE reserved IS NOT NULL;

CREATE INDEX moving_spaces_move ON moving_spaces(move_id);

CREATE INDEX space_parents_parent ON space_parents(parent_id);

CREATE INDEX space_agent_state_execution ON space_agent_state(execution_id);

CREATE INDEX space_turn_retries_execution ON space_turn_retries(execution_id);

CREATE INDEX gate_verdicts_action ON gate_verdicts(space_id, action);

CREATE INDEX executions_space ON executions(space_id);

CREATE UNIQUE INDEX agent_queue_job_handles ON agent_queue(repository_id, handle)
    WHERE kind = 'job';

CREATE INDEX agent_queue_scopes ON agent_queue(scope_space_id);

CREATE INDEX agent_queue_space ON agent_queue(space_id);

CREATE INDEX claim_subjects_by_subject ON claim_subjects(subject);

CREATE INDEX hub_pool_claimed_by ON hub_pool(claimed_by);

CREATE INDEX agent_queue_blocker_targets ON agent_queue_blockers(kind, target);

CREATE INDEX alerts_unread ON alerts(recipient_id, read, id);

CREATE UNIQUE INDEX alerts_by_seq ON alerts(seq);

CREATE UNIQUE INDEX threads_number ON threads(space_number, number);

CREATE INDEX threads_space ON threads(space_id, id);

CREATE INDEX threads_holder ON threads(holder_id);

CREATE INDEX threads_review ON threads(review_id) WHERE review_id IS NOT NULL;

CREATE INDEX threads_opener ON threads(opener_id) WHERE opener_id IS NOT NULL;

CREATE VIEW space_numbers AS
    SELECT number FROM spaces WHERE number IS NOT NULL
    UNION ALL SELECT space_number FROM access_requests WHERE space_id IS NULL;

CREATE VIEW free_space_number AS
    SELECT MIN(n) AS number FROM (SELECT 1 AS n UNION ALL SELECT number+1 FROM space_numbers)
        WHERE n NOT IN (SELECT number FROM space_numbers);

CREATE VIEW hub_held_numbers AS
    SELECT member_id, number, NULL AS space_id FROM hub_reserved_numbers
    UNION ALL SELECT member_id, number, space_id FROM hub_space_copies;

INSERT INTO "sqlite_sequence" VALUES ('thread_code', 0);

INSERT INTO "sqlite_sequence" VALUES ('thread_posts', 0);

INSERT INTO "sqlite_sequence" VALUES ('space_events', 0);

INSERT INTO "sqlite_sequence" VALUES ('agent_queue', 0);

INSERT INTO "sqlite_sequence" VALUES ('alerts', 0);

INSERT INTO "sqlite_sequence" VALUES ('threads', 0);

INSERT INTO "journal_pruned" VALUES (0);

INSERT INTO "app_revisions" VALUES (1, 0);

INSERT INTO "alert_sequence" VALUES (1, 0);

INSERT INTO "spaces" VALUES ('00000000-0000-0000-0000-000000000000', NULL, 'user', 0, 'root', NULL, 0, NULL, NULL, 0);

CREATE TRIGGER agent_handoff_started AFTER UPDATE OF session ON agent_handoffs
WHEN OLD.session IS NULL AND NEW.session IS NOT NULL BEGIN
    SELECT journal_append('converted', NEW.space_id,
        json_object('record', json(NEW.record), 'session', NEW.session));
END;

CREATE TRIGGER demo_started AFTER UPDATE OF has_run ON demos
WHEN NEW.has_run AND NOT OLD.has_run BEGIN
    SELECT journal_append('demo_started', NEW.workspace_id,
        json_object('name', NEW.name, 'record', json(NEW.record)));
END;

CREATE TRIGGER demo_stopped AFTER DELETE ON demos WHEN OLD.has_run BEGIN
    SELECT journal_append('demo_stopped', OLD.workspace_id,
        json_object('name', OLD.name, 'record', json(OLD.record)));
END;

CREATE TRIGGER hub_packages_ended AFTER DELETE ON hub_spaces BEGIN
    DELETE FROM hub_packages
        WHERE space_id=OLD.space_id AND member_id=OLD.member_id;
END;

CREATE TRIGGER hub_packages_handed_over AFTER UPDATE OF member_id ON hub_spaces
    WHEN OLD.member_id <> NEW.member_id BEGIN
    DELETE FROM hub_packages
        WHERE space_id=OLD.space_id AND member_id=OLD.member_id;
END;

CREATE TRIGGER simulator_acquired AFTER UPDATE OF state ON simulators
WHEN NEW.state='leased' AND OLD.state IS NOT 'leased' BEGIN
    SELECT journal_append('simulator_acquired', NEW.workspace_id,
        json_object('record', json(NEW.record)));
END;

CREATE TRIGGER simulator_released AFTER UPDATE OF state ON simulators
WHEN OLD.state='leased' AND NEW.state IS NOT 'leased' BEGIN
    SELECT journal_append('simulator_released', OLD.workspace_id,
        json_object('record', json(OLD.record)));
END;

CREATE TRIGGER simulator_deleted AFTER DELETE ON simulators
WHEN OLD.state='leased' BEGIN
    SELECT journal_append('simulator_released', OLD.workspace_id,
        json_object('record', json(OLD.record)));
END;

CREATE TRIGGER space_events_retention AFTER INSERT ON space_events
WHEN NEW.bulk BEGIN
    UPDATE journal_pruned SET id=MAX(id, COALESCE((
        SELECT id FROM space_events WHERE space_id=NEW.space_id AND bulk
            ORDER BY id DESC LIMIT 1 OFFSET 500
    ), 0));
    DELETE FROM space_events WHERE space_id=NEW.space_id AND bulk AND id <= (
        SELECT id FROM space_events WHERE space_id=NEW.space_id AND bulk
            ORDER BY id DESC LIMIT 1 OFFSET 500
    );
END;

CREATE TRIGGER file_added AFTER INSERT ON space_files BEGIN
    SELECT journal_append('file_added', NEW.space_id,
        json_object('id', NEW.id, 'space_id', NEW.space_id, 'space', NEW.space,
            'repository_id', NEW.repository_id, 'source', NEW.source, 'name', NEW.name,
            'title', NEW.title, 'path', NEW.path, 'bytes', NEW.bytes,
            'created_at', NEW.created_at, 'attached_by', json(NEW.attached_by),
            'session', json(NEW.session)));
END;

CREATE TRIGGER file_removed AFTER DELETE ON space_files BEGIN
    SELECT journal_append('file_removed', OLD.space_id,
        json_object('id', OLD.id, 'space_id', OLD.space_id, 'space', OLD.space,
            'repository_id', OLD.repository_id, 'source', OLD.source, 'name', OLD.name,
            'title', OLD.title, 'path', OLD.path, 'bytes', OLD.bytes,
            'created_at', OLD.created_at, 'attached_by', json(OLD.attached_by),
            'session', json(OLD.session)));
END;

CREATE TRIGGER thread_posted AFTER INSERT ON thread_posts WHEN NOT NEW.forwards BEGIN
    SELECT journal_append('thread_posted', space_id,
        json_object('thread_id', NEW.thread_id, 'text', NEW.text, 'sender', NEW.sender,
            'sender_name', NEW.sender_name, 'forwarded_to', NEW.forwarded_to,
            'forwarded_name', NEW.forwarded_name))
        FROM threads WHERE id=NEW.thread_id AND NOT held;
END;

CREATE TRIGGER thread_forwarded AFTER INSERT ON thread_posts WHEN NEW.forwards BEGIN
    SELECT journal_append('thread_forwarded', space_id,
        json_object('thread_id', NEW.thread_id, 'text', NEW.text, 'sender', NEW.sender,
            'sender_name', NEW.sender_name, 'forwarded_to', NEW.forwarded_to,
            'forwarded_name', NEW.forwarded_name))
        FROM threads WHERE id=NEW.thread_id AND NOT held;
END;

CREATE TRIGGER workspace_lifecycle_changed AFTER UPDATE OF state ON workspaces
WHEN NEW.state IS NOT OLD.state BEGIN
    UPDATE workspaces SET lifecycle_generation=lifecycle_generation+1 WHERE id=NEW.id;
END;

CREATE TRIGGER workspace_base_recorded AFTER UPDATE OF base_ref ON workspaces
WHEN OLD.base_ref IS NULL AND NEW.base_ref IS NOT NULL BEGIN
    SELECT journal_amend_created_base(NEW.id, NEW.base_ref);
END;

CREATE TRIGGER workspace_base_removed BEFORE DELETE ON workspaces BEGIN
    SELECT journal_append('base_changed', id,
        json_object('base_workspace_id', OLD.base_workspace_id))
        FROM workspaces WHERE base_workspace_id=OLD.id;
    UPDATE workspaces SET base_workspace_id=OLD.base_workspace_id WHERE base_workspace_id=OLD.id;
END;

CREATE TRIGGER workspace_branch_changed AFTER UPDATE OF observed_branch ON workspaces
WHEN NEW.observed_branch IS NOT OLD.observed_branch BEGIN
    SELECT journal_append('branch_changed', NEW.id, json_object());
END;

CREATE TRIGGER workspace_branch_renamed AFTER UPDATE OF branch ON workspaces
WHEN NEW.branch IS NOT OLD.branch BEGIN
    SELECT journal_append('renamed', NEW.id, json_object());
END;

CREATE TRIGGER workspace_ready AFTER UPDATE OF state ON workspaces
WHEN NEW.state='ready' AND OLD.state IN ('preparing','failed','reconciling')
    AND NEW.error IS NULL BEGIN
    SELECT journal_append('ready', NEW.id, json_object());
END;

CREATE TRIGGER workspace_setup_failed AFTER UPDATE OF state ON workspaces
WHEN NEW.state='failed' AND OLD.state='preparing' BEGIN
    SELECT journal_append('setup_failed', NEW.id, json_object('error', NEW.error));
END;

CREATE TRIGGER space_renamed AFTER UPDATE OF name ON spaces
WHEN NEW.name IS NOT OLD.name BEGIN
    SELECT journal_append('renamed', NEW.id, json_object());
END;

CREATE TRIGGER space_leaving BEFORE DELETE ON spaces BEGIN
    SELECT journal_append('child_removed', parent_id, json_object('id', OLD.id))
        FROM space_parents WHERE space_id=OLD.id;
END;

CREATE TRIGGER space_created AFTER INSERT ON spaces BEGIN
    UPDATE spaces SET number=(SELECT number FROM free_space_number)
        WHERE id=NEW.id AND number IS NULL;
    SELECT journal_append('created', NEW.id, json_object());
    SELECT journal_append('ready', NEW.id, json_object())
        WHERE NEW.id IN (SELECT id FROM workspaces WHERE state='ready');
    SELECT journal_append('child_created', parent_id, json_object('id', NEW.id))
        FROM space_parents WHERE space_id=NEW.id;
END;

CREATE TRIGGER space_parent_changed AFTER UPDATE OF parent_id ON space_parents
WHEN NEW.parent_id IS NOT OLD.parent_id BEGIN
    SELECT journal_append('parent_changed', NEW.space_id,
        json_object('parent_id', NEW.parent_id));
END;

CREATE TRIGGER space_review_ready AFTER INSERT ON space_review BEGIN
    SELECT journal_append('review_ready', NEW.space_id,
        json_object('kind', NEW.kind, 'url', NEW.url));
END;

CREATE TRIGGER space_review_ready_again AFTER UPDATE ON space_review BEGIN
    SELECT journal_append('review_ready', NEW.space_id,
        json_object('kind', NEW.kind, 'url', NEW.url));
END;

CREATE TRIGGER space_review_cleared AFTER DELETE ON space_review BEGIN
    SELECT journal_append('review_cleared', OLD.space_id,
        json_object('kind', OLD.kind, 'url', OLD.url));
END;

CREATE TRIGGER space_agent_state_turn_kept AFTER DELETE ON space_agent_state
WHEN OLD.space_id IN (SELECT id FROM spaces) BEGIN
    INSERT INTO space_turns(space_id,turn) VALUES (OLD.space_id,OLD.turn)
        ON CONFLICT(space_id) DO UPDATE SET turn=max(turn,excluded.turn);
END;

CREATE TRIGGER space_agent_state_set AFTER INSERT ON space_agent_state BEGIN
    SELECT journal_append('agent_state', NEW.space_id, json_object('state', NEW.state));
END;

CREATE TRIGGER space_agent_state_changed AFTER UPDATE OF state ON space_agent_state
WHEN OLD.state IS NOT NEW.state BEGIN
    SELECT journal_append('agent_state', NEW.space_id, json_object('state', NEW.state));
END;

CREATE TRIGGER space_agent_state_cleared AFTER DELETE ON space_agent_state BEGIN
    SELECT journal_append('agent_state', OLD.space_id, json_object('state', NULL));
END;

CREATE TRIGGER space_completed AFTER INSERT ON space_completion BEGIN
    SELECT journal_append('completed', NEW.space_id, json_object('cause', NEW.cause));
END;

CREATE TRIGGER space_undone AFTER DELETE ON space_completion BEGIN
    SELECT journal_append('undone', OLD.space_id, json_object());
END;

CREATE TRIGGER space_completed_again AFTER UPDATE OF record ON space_completion
WHEN NEW.error IS NULL BEGIN
    SELECT journal_append('completed', NEW.space_id, json_object('cause', NEW.cause));
END;

CREATE TRIGGER space_turn_retry_execution_ended AFTER DELETE ON executions BEGIN
    DELETE FROM space_turn_retries WHERE execution_id=OLD.id
        AND NOT EXISTS (SELECT 1 FROM agent_queue WHERE execution_id=OLD.id);
END;

CREATE TRIGGER space_turn_retry_restore_ended AFTER DELETE ON agent_queue
WHEN OLD.execution_id IS NOT NULL BEGIN
    DELETE FROM space_turn_retries WHERE execution_id=OLD.execution_id AND delivered=0
        AND NOT EXISTS (SELECT 1 FROM executions WHERE id=OLD.execution_id);
END;

CREATE TRIGGER space_parent_set AFTER INSERT ON space_parents
WHEN NEW.parent_id<>'00000000-0000-0000-0000-000000000000' BEGIN
    SELECT journal_append('parent_changed', NEW.space_id,
        json_object('parent_id', NEW.parent_id));
END;

CREATE TRIGGER space_parent_cleared AFTER DELETE ON space_parents
WHEN OLD.parent_id<>'00000000-0000-0000-0000-000000000000' BEGIN
    SELECT journal_append('parent_changed', OLD.space_id, json_object('parent_id', NULL));
END;

CREATE TRIGGER alert_places AFTER INSERT ON alerts BEGIN
    UPDATE alert_sequence SET last=last+1;
    UPDATE alerts SET seq=(SELECT last FROM alert_sequence) WHERE id=NEW.id;
END;

CREATE TRIGGER space_changes_resolved AFTER UPDATE OF outcome ON threads
WHEN NEW.outcome IS NOT NULL BEGIN
    DELETE FROM space_current_thread WHERE thread_id=NEW.id;
END;

CREATE TRIGGER space_changes_parties_changed AFTER UPDATE OF holder_id,space_id ON threads
BEGIN
    DELETE FROM space_current_thread WHERE thread_id=NEW.id
        AND space_id IS NOT NEW.holder_id AND space_id IS NOT NEW.space_id;
END;

CREATE TRIGGER thread_opened AFTER INSERT ON threads WHEN NOT NEW.held BEGIN
    SELECT journal_append('thread_opened', NEW.space_id,
        json_object('space_number', NEW.space_number, 'number', NEW.number, 'name', NEW.name));
END;

CREATE TRIGGER thread_released AFTER UPDATE OF held ON threads
WHEN OLD.held AND NOT NEW.held BEGIN
    SELECT journal_append('thread_opened', NEW.space_id,
        json_object('space_number', NEW.space_number, 'number', NEW.number, 'name', NEW.name));
    SELECT journal_append('thread_posted', NEW.space_id,
        json_object('thread_id', thread_id, 'text', text, 'sender', sender,
            'sender_name', sender_name, 'forwarded_to', forwarded_to,
            'forwarded_name', forwarded_name))
        FROM thread_posts WHERE thread_id=NEW.id AND NOT forwards ORDER BY id;
END;

CREATE TRIGGER thread_resolved AFTER UPDATE OF outcome,cause,outcome_details ON threads
WHEN (OLD.outcome IS NOT NEW.outcome OR OLD.cause IS NOT NEW.cause
        OR OLD.outcome_details IS NOT NEW.outcome_details)
    AND NOT NEW.held BEGIN
    SELECT journal_append('thread_resolved', NEW.space_id,
        json_object('space_number', NEW.space_number, 'number', NEW.number, 'name', NEW.name,
            'outcome', NEW.outcome));
END;
