-- Each column that holds JSON says so: a CHECK on the column alone, which
-- refuses text that is no JSON. Each table is rebuilt with its indexes and
-- triggers as they were. The rebuilt tables keep their AUTOINCREMENT
-- sequences, so their IDs are not reused.
CREATE TEMP TABLE kept_sequences AS SELECT name,seq FROM sqlite_sequence
    WHERE name IN ('agent_handoffs','agent_queue','alerts','reviews','simulator_clean_requests','space_changes','space_events','space_files','thread_posts','threads','trigger_runs');
-- Other tables' triggers name the rebuilt tables, which the renames leave to
-- name the rebuilt ones.
PRAGMA legacy_alter_table=ON;

CREATE TABLE access_requests_marked (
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
INSERT INTO access_requests_marked(rowid,id,space_id,repository_id,proposer_id,target_key,name,status,decider,gate,operation,record,active,number,space_number)
    SELECT rowid,id,space_id,repository_id,proposer_id,target_key,name,status,decider,gate,operation,record,active,number,space_number FROM access_requests;
DROP TABLE access_requests;
ALTER TABLE access_requests_marked RENAME TO access_requests;
CREATE UNIQUE INDEX access_request_name
    ON access_requests(space_id,target_key,name) WHERE active=1;
CREATE INDEX access_request_target ON access_requests(space_id,target_key);
CREATE UNIQUE INDEX access_request_number ON access_requests(space_number, number);
CREATE INDEX access_request_repository ON access_requests(repository_id);
CREATE INDEX access_request_decider ON access_requests(decider) WHERE decider IS NOT NULL;
CREATE INDEX access_request_proposer ON access_requests(proposer_id)
    WHERE proposer_id IS NOT NULL;

CREATE TABLE agent_handoffs_marked (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    agent TEXT NOT NULL,
    session TEXT,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO agent_handoffs_marked(id,space_id,agent,session,record)
    SELECT id,space_id,agent,session,record FROM agent_handoffs;
DROP TABLE agent_handoffs;
ALTER TABLE agent_handoffs_marked RENAME TO agent_handoffs;
CREATE INDEX agent_handoffs_space ON agent_handoffs(space_id, session);
CREATE TRIGGER agent_handoff_started AFTER UPDATE OF session ON agent_handoffs
WHEN OLD.session IS NULL AND NEW.session IS NOT NULL BEGIN
    SELECT journal_append('converted', NEW.space_id,
        json_object('record', json(NEW.record), 'session', NEW.session));
END;

CREATE TABLE agent_queue_marked (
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
    opens_workspace_id TEXT REFERENCES workspaces(id) ON DELETE CASCADE,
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
    CHECK(CASE kind
        WHEN 'launch' THEN plan IS NOT NULL AND env IS NOT NULL AND execution_id IS NULL
            AND job IS NULL AND handle IS NULL
        WHEN 'restore' THEN plan IS NULL AND execution_id IS NOT NULL AND space_id IS NOT NULL
            AND job IS NULL AND handle IS NULL
        ELSE plan IS NULL AND env IS NULL AND execution_id IS NULL AND job IS NOT NULL
            AND handle IS NOT NULL
    END)
);
INSERT INTO agent_queue_marked(seq,id,kind,repository_id,name,agent,issue_title,plan,env,execution_id,state,created_at,seen_at,space_id,opens_workspace_id,base_branch,automatic,job,handle,mode,narrowing,scope_space_id,priority,stop_reason,wakes_when,issue_labels,source,starts_at_once)
    SELECT seq,id,kind,repository_id,name,agent,issue_title,plan,env,execution_id,state,created_at,seen_at,space_id,opens_workspace_id,base_branch,automatic,job,handle,mode,narrowing,scope_space_id,priority,stop_reason,wakes_when,issue_labels,source,starts_at_once FROM agent_queue;
DROP TABLE agent_queue;
ALTER TABLE agent_queue_marked RENAME TO agent_queue;
CREATE INDEX agent_queue_opens ON agent_queue(opens_workspace_id);
CREATE UNIQUE INDEX agent_queue_job_handles ON agent_queue(repository_id, handle)
    WHERE kind = 'job';
CREATE INDEX agent_queue_scopes ON agent_queue(scope_space_id);
CREATE INDEX agent_queue_space ON agent_queue(space_id);
CREATE TRIGGER space_turn_retry_restore_ended AFTER DELETE ON agent_queue
WHEN OLD.execution_id IS NOT NULL BEGIN
    DELETE FROM space_turn_retries WHERE execution_id=OLD.execution_id AND delivered=0
        AND NOT EXISTS (SELECT 1 FROM executions WHERE id=OLD.execution_id);
END;

CREATE TABLE agent_restarts_marked (
    space_id TEXT PRIMARY KEY,
    restart TEXT NOT NULL CHECK (json_valid(restart)),
    asked_by TEXT,
    recorded_at INTEGER NOT NULL,
    generation TEXT NOT NULL,
    execution TEXT NOT NULL,
    begun INTEGER NOT NULL DEFAULT 0 CHECK(begun IN (0,1))
);
INSERT INTO agent_restarts_marked(rowid,space_id,restart,asked_by,recorded_at,generation,execution,begun)
    SELECT rowid,space_id,restart,asked_by,recorded_at,generation,execution,begun FROM agent_restarts;
DROP TABLE agent_restarts;
ALTER TABLE agent_restarts_marked RENAME TO agent_restarts;

CREATE TABLE alerts_marked (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    created_at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    sender TEXT NOT NULL CHECK(sender IN ('user','space','shoal')),
    recipient_id TEXT,
    space TEXT,
    space_id TEXT,
    subject TEXT,
    message TEXT NOT NULL,
    wakes INTEGER NOT NULL DEFAULT 1 CHECK(wakes IN (0,1)),
    for_user INTEGER NOT NULL DEFAULT 0 CHECK(for_user IN (0,1)),
    read INTEGER NOT NULL DEFAULT 0 CHECK(read IN (0,1)), in_chat INTEGER NOT NULL DEFAULT 0 CHECK(in_chat IN (0,1)), relayed_files TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(relayed_files)),
    CHECK(sender <> 'space' OR space_id IS NOT NULL)
);
INSERT INTO alerts_marked(id,created_at,kind,sender,recipient_id,space,space_id,subject,message,wakes,for_user,read,in_chat,relayed_files)
    SELECT id,created_at,kind,sender,recipient_id,space,space_id,subject,message,wakes,for_user,read,in_chat,relayed_files FROM alerts;
DROP TABLE alerts;
ALTER TABLE alerts_marked RENAME TO alerts;
CREATE INDEX alerts_unread ON alerts(recipient_id, read, id);

CREATE TABLE changed_on_both_sides_marked (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    target TEXT NOT NULL,
    target_commit TEXT NOT NULL,
    head TEXT NOT NULL,
    files TEXT NOT NULL CHECK (json_valid(files))
);
INSERT INTO changed_on_both_sides_marked(rowid,workspace_id,target,target_commit,head,files)
    SELECT rowid,workspace_id,target,target_commit,head,files FROM changed_on_both_sides;
DROP TABLE changed_on_both_sides;
ALTER TABLE changed_on_both_sides_marked RENAME TO changed_on_both_sides;

CREATE TABLE chat_marks_marked (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    thread_id INTEGER REFERENCES threads(id) ON DELETE CASCADE,
    alert TEXT CHECK (json_valid(alert)),
    CHECK((thread_id IS NULL) <> (alert IS NULL))
);
INSERT INTO chat_marks_marked(rowid,execution_id,thread_id,alert)
    SELECT rowid,execution_id,thread_id,alert FROM chat_marks;
DROP TABLE chat_marks;
ALTER TABLE chat_marks_marked RENAME TO chat_marks;

CREATE TABLE checkpoints_marked (
    workspace_id TEXT NOT NULL,
    number INTEGER NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(workspace_id, number)
);
INSERT INTO checkpoints_marked(rowid,workspace_id,number,repository_id,expires_at,record)
    SELECT rowid,workspace_id,number,repository_id,expires_at,record FROM checkpoints;
DROP TABLE checkpoints;
ALTER TABLE checkpoints_marked RENAME TO checkpoints;

CREATE TABLE ci_jobs_marked (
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
);
INSERT INTO ci_jobs_marked(rowid,id,repository_id,workspace_id,execution_id,job,handle,started_at,launched_at,peak_memory,usage_recorded,runner_id,cut_short,oom_killed)
    SELECT rowid,id,repository_id,workspace_id,execution_id,job,handle,started_at,launched_at,peak_memory,usage_recorded,runner_id,cut_short,oom_killed FROM ci_jobs;
DROP TABLE ci_jobs;
ALTER TABLE ci_jobs_marked RENAME TO ci_jobs;

CREATE TABLE demo_viewers_marked (
    execution_id TEXT PRIMARY KEY REFERENCES demos(execution_id) ON DELETE CASCADE,
    port INTEGER NOT NULL,
    process TEXT NOT NULL CHECK (json_valid(process)),
    serving INTEGER NOT NULL CHECK(serving IN (0,1))
);
INSERT INTO demo_viewers_marked(rowid,execution_id,port,process,serving)
    SELECT rowid,execution_id,port,process,serving FROM demo_viewers;
DROP TABLE demo_viewers;
ALTER TABLE demo_viewers_marked RENAME TO demo_viewers;

CREATE TABLE demos_marked (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    has_run INTEGER NOT NULL DEFAULT 0 CHECK(has_run IN (0,1)),
    UNIQUE(workspace_id,name)
);
INSERT INTO demos_marked(rowid,execution_id,workspace_id,name,started_at,record,has_run)
    SELECT rowid,execution_id,workspace_id,name,started_at,record,has_run FROM demos;
DROP TABLE demos;
ALTER TABLE demos_marked RENAME TO demos;
CREATE TRIGGER demo_started AFTER UPDATE OF has_run ON demos
WHEN NEW.has_run AND NOT OLD.has_run BEGIN
    SELECT journal_append('demo_started', NEW.workspace_id,
        json_object('name', NEW.name, 'record', json(NEW.record)));
END;
CREATE TRIGGER demo_stopped AFTER DELETE ON demos WHEN OLD.has_run BEGIN
    SELECT journal_append('demo_stopped', OLD.workspace_id,
        json_object('name', OLD.name, 'record', json(OLD.record)));
END;

CREATE TABLE executions_marked (
            id TEXT PRIMARY KEY, space_id TEXT NOT NULL, state TEXT NOT NULL
        , wrapper TEXT CHECK (json_valid(wrapper)), child TEXT CHECK (json_valid(child)), group_id INTEGER, scope_token TEXT, origin TEXT CHECK (json_valid(origin)), agent TEXT, agent_execution TEXT, model TEXT, effort TEXT, mode TEXT, narrowing TEXT CHECK (json_valid(narrowing)), origin_host TEXT, origin_place TEXT, origin_instance TEXT);
INSERT INTO executions_marked(rowid,id,space_id,state,wrapper,child,group_id,scope_token,origin,agent,agent_execution,model,effort,mode,narrowing,origin_host,origin_place,origin_instance)
    SELECT rowid,id,space_id,state,wrapper,child,group_id,scope_token,origin,agent,agent_execution,model,effort,mode,narrowing,origin_host,origin_place,origin_instance FROM executions;
DROP TABLE executions;
ALTER TABLE executions_marked RENAME TO executions;
CREATE INDEX executions_space ON executions(space_id);
CREATE TRIGGER space_turn_retry_execution_ended AFTER DELETE ON executions BEGIN
    DELETE FROM space_turn_retries WHERE execution_id=OLD.id
        AND NOT EXISTS (SELECT 1 FROM agent_queue WHERE execution_id=OLD.id);
END;

CREATE TABLE failed_launches_marked (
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
INSERT INTO failed_launches_marked(rowid,id,space_id,repository_id,name,agent,issue_title,issue_labels,plan,env,created_at,mode,narrowing,scope_space_id,priority,source,error,failed_at)
    SELECT rowid,id,space_id,repository_id,name,agent,issue_title,issue_labels,plan,env,created_at,mode,narrowing,scope_space_id,priority,source,error,failed_at FROM failed_launches;
DROP TABLE failed_launches;
ALTER TABLE failed_launches_marked RENAME TO failed_launches;

CREATE TABLE gate_sessions_marked (
    space_id TEXT NOT NULL,
    subject TEXT NOT NULL,
    agent TEXT NOT NULL,
    -- The JSON rules the session's opening gave it.
    rules TEXT NOT NULL CHECK (json_valid(rules)),
    session TEXT NOT NULL,
    seen TEXT,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY(space_id, subject)
);
INSERT INTO gate_sessions_marked(rowid,space_id,subject,agent,rules,session,seen,updated_at)
    SELECT rowid,space_id,subject,agent,rules,session,seen,updated_at FROM gate_sessions;
DROP TABLE gate_sessions;
ALTER TABLE gate_sessions_marked RENAME TO gate_sessions;

CREATE TABLE hub_known_tree_marked (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    tree TEXT NOT NULL CHECK (json_valid(tree))
);
INSERT INTO hub_known_tree_marked(id,tree)
    SELECT id,tree FROM hub_known_tree;
DROP TABLE hub_known_tree;
ALTER TABLE hub_known_tree_marked RENAME TO hub_known_tree;

CREATE TABLE hub_membership_marked (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    member_id TEXT NOT NULL,
    name TEXT NOT NULL,
    private_key BLOB NOT NULL,
    hub_key TEXT NOT NULL,
    url TEXT,
    connect TEXT CHECK (json_valid(connect)),
    joined_at INTEGER NOT NULL,
    revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0,1)),
    CHECK((url IS NULL) <> (connect IS NULL))
);
INSERT INTO hub_membership_marked(id,member_id,name,private_key,hub_key,url,connect,joined_at,revoked)
    SELECT id,member_id,name,private_key,hub_key,url,connect,joined_at,revoked FROM hub_membership;
DROP TABLE hub_membership;
ALTER TABLE hub_membership_marked RENAME TO hub_membership;

CREATE TABLE hub_outbox_marked (
    seq INTEGER PRIMARY KEY,
    call TEXT NOT NULL CHECK (json_valid(call)),
    queued_at INTEGER NOT NULL
);
INSERT INTO hub_outbox_marked(seq,call,queued_at)
    SELECT seq,call,queued_at FROM hub_outbox;
DROP TABLE hub_outbox;
ALTER TABLE hub_outbox_marked RENAME TO hub_outbox;

CREATE TABLE hub_packages_marked (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    built_at INTEGER NOT NULL,
    size INTEGER NOT NULL,
    kept_at INTEGER NOT NULL
, start TEXT CHECK (json_valid(start)), within TEXT);
INSERT INTO hub_packages_marked(rowid,space_id,member_id,built_at,size,kept_at,start,within)
    SELECT rowid,space_id,member_id,built_at,size,kept_at,start,within FROM hub_packages;
DROP TABLE hub_packages;
ALTER TABLE hub_packages_marked RENAME TO hub_packages;
CREATE INDEX hub_packages_member ON hub_packages(member_id);

CREATE TABLE hub_queue_marked (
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
INSERT INTO hub_queue_marked(seq,member_id,sender_id,sender_space,call,summary,queued_at,expires_at,delivering)
    SELECT seq,member_id,sender_id,sender_space,call,summary,queued_at,expires_at,delivering FROM hub_queue;
DROP TABLE hub_queue;
ALTER TABLE hub_queue_marked RENAME TO hub_queue;
CREATE INDEX hub_queue_member ON hub_queue(member_id, seq);

CREATE TABLE hub_repositories_marked (
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    repository_id TEXT NOT NULL,
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    PRIMARY KEY(member_id, repository_id)
);
INSERT INTO hub_repositories_marked(rowid,member_id,repository_id,summary)
    SELECT rowid,member_id,repository_id,summary FROM hub_repositories;
DROP TABLE hub_repositories;
ALTER TABLE hub_repositories_marked RENAME TO hub_repositories;

CREATE TABLE hub_shared_items_marked (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT CHECK (json_valid(value)),
    revision INTEGER NOT NULL,
    PRIMARY KEY(kind, key)
);
INSERT INTO hub_shared_items_marked(rowid,kind,key,value,revision)
    SELECT rowid,kind,key,value,revision FROM hub_shared_items;
DROP TABLE hub_shared_items;
ALTER TABLE hub_shared_items_marked RENAME TO hub_shared_items;

CREATE TABLE hub_space_copies_marked (
    space_id TEXT NOT NULL,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    number INTEGER NOT NULL,
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    since INTEGER NOT NULL,
    handed_over INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(space_id, member_id)
);
INSERT INTO hub_space_copies_marked(rowid,space_id,member_id,number,summary,since,handed_over)
    SELECT rowid,space_id,member_id,number,summary,since,handed_over FROM hub_space_copies;
DROP TABLE hub_space_copies;
ALTER TABLE hub_space_copies_marked RENAME TO hub_space_copies;

CREATE TABLE hub_spaces_marked (
    space_id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES hub_members(id),
    number INTEGER NOT NULL,
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    reported_at INTEGER NOT NULL
);
INSERT INTO hub_spaces_marked(rowid,space_id,member_id,number,summary,reported_at)
    SELECT rowid,space_id,member_id,number,summary,reported_at FROM hub_spaces;
DROP TABLE hub_spaces;
ALTER TABLE hub_spaces_marked RENAME TO hub_spaces;
CREATE INDEX hub_spaces_member ON hub_spaces(member_id);
CREATE TRIGGER hub_packages_ended AFTER DELETE ON hub_spaces BEGIN
    DELETE FROM hub_packages
        WHERE space_id=OLD.space_id AND member_id=OLD.member_id;
END;
CREATE TRIGGER hub_packages_handed_over AFTER UPDATE OF member_id ON hub_spaces
    WHEN OLD.member_id <> NEW.member_id BEGIN
    DELETE FROM hub_packages
        WHERE space_id=OLD.space_id AND member_id=OLD.member_id;
END;

CREATE TABLE hub_user_alerts_marked (
    member_id TEXT NOT NULL,
    id INTEGER NOT NULL,
    alert TEXT NOT NULL CHECK (json_valid(alert)), read_marked INTEGER NOT NULL DEFAULT 0
    CHECK(read_marked IN (0,1)), deleted INTEGER NOT NULL DEFAULT 0
    CHECK(deleted IN (0,1)),
    PRIMARY KEY(member_id, id)
);
INSERT INTO hub_user_alerts_marked(rowid,member_id,id,alert,read_marked,deleted)
    SELECT rowid,member_id,id,alert,read_marked,deleted FROM hub_user_alerts;
DROP TABLE hub_user_alerts;
ALTER TABLE hub_user_alerts_marked RENAME TO hub_user_alerts;

CREATE TABLE merge_runs_marked (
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
INSERT INTO merge_runs_marked(rowid,space_id,pr_url,remote_url,merge_commit,branch,merged_at,looking,runs,ended)
    SELECT rowid,space_id,pr_url,remote_url,merge_commit,branch,merged_at,looking,runs,ended FROM merge_runs;
DROP TABLE merge_runs;
ALTER TABLE merge_runs_marked RENAME TO merge_runs;

CREATE TABLE owned_places_marked (
            origin_host TEXT NOT NULL,
            server TEXT NOT NULL,
            origin_place TEXT NOT NULL,
            space_id TEXT NOT NULL,
            origin TEXT NOT NULL CHECK (json_valid(origin)), origin_instance TEXT,
            PRIMARY KEY (origin_host, server, origin_place)
        );
INSERT INTO owned_places_marked(rowid,origin_host,server,origin_place,space_id,origin,origin_instance)
    SELECT rowid,origin_host,server,origin_place,space_id,origin,origin_instance FROM owned_places;
DROP TABLE owned_places;
ALTER TABLE owned_places_marked RENAME TO owned_places;

CREATE TABLE pending_moves_marked (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    move_order TEXT NOT NULL CHECK (json_valid(move_order)),
    operation_id TEXT,
    created_at INTEGER NOT NULL
);
INSERT INTO pending_moves_marked(rowid,space_id,move_order,operation_id,created_at)
    SELECT rowid,space_id,move_order,operation_id,created_at FROM pending_moves;
DROP TABLE pending_moves;
ALTER TABLE pending_moves_marked RENAME TO pending_moves;

CREATE TABLE pending_updates_marked (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    updates TEXT NOT NULL CHECK (json_valid(updates)),
    PRIMARY KEY(space_id,url)
);
INSERT INTO pending_updates_marked(rowid,space_id,url,updates)
    SELECT rowid,space_id,url,updates FROM pending_updates;
DROP TABLE pending_updates;
ALTER TABLE pending_updates_marked RENAME TO pending_updates;

CREATE TABLE pr_activity_marked (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)), state TEXT,
    PRIMARY KEY(space_id,url)
);
INSERT INTO pr_activity_marked(rowid,space_id,url,record,state)
    SELECT rowid,space_id,url,record,state FROM pr_activity;
DROP TABLE pr_activity;
ALTER TABLE pr_activity_marked RENAME TO pr_activity;

CREATE TABLE pr_cleanup_marked (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO pr_cleanup_marked(rowid,space_id,record)
    SELECT rowid,space_id,record FROM pr_cleanup;
DROP TABLE pr_cleanup;
ALTER TABLE pr_cleanup_marked RENAME TO pr_cleanup;

CREATE TABLE removed_spaces_marked (
    space_id TEXT PRIMARY KEY,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    chat INTEGER NOT NULL CHECK(chat IN (0,1)),
    name TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record))
, chat_workspace_id TEXT, checkpoint_expires_at INTEGER);
INSERT INTO removed_spaces_marked(rowid,space_id,repository_id,chat,name,expires_at,record,chat_workspace_id,checkpoint_expires_at)
    SELECT rowid,space_id,repository_id,chat,name,expires_at,record,chat_workspace_id,checkpoint_expires_at FROM removed_spaces;
DROP TABLE removed_spaces;
ALTER TABLE removed_spaces_marked RENAME TO removed_spaces;
CREATE TRIGGER thread_removal_forgotten AFTER DELETE ON removed_spaces BEGIN
    DELETE FROM threads WHERE space_id=OLD.space_id
        AND NOT EXISTS (SELECT 1 FROM spaces WHERE id=OLD.space_id);
END;
CREATE TRIGGER space_changes_removal_forgotten AFTER DELETE ON removed_spaces BEGIN
    DELETE FROM space_changes WHERE space_id=OLD.space_id AND thread_id IS NULL
        AND id NOT IN (SELECT change_id FROM thread_post_changes)
        AND NOT EXISTS (SELECT 1 FROM spaces WHERE id=OLD.space_id);
    DELETE FROM space_change_numbers WHERE space_id=OLD.space_id
        AND NOT EXISTS (SELECT 1 FROM spaces WHERE id=OLD.space_id)
        AND NOT EXISTS (SELECT 1 FROM space_changes WHERE space_id=OLD.space_id);
END;
CREATE TRIGGER agent_handoff_removal_forgotten AFTER DELETE ON removed_spaces BEGIN
    DELETE FROM agent_handoffs WHERE space_id=OLD.space_id
        AND NOT EXISTS (SELECT 1 FROM spaces WHERE id=OLD.space_id);
END;

CREATE TABLE repository_agent_environments_marked (
    repository_id TEXT NOT NULL,
    environment TEXT NOT NULL CHECK (json_valid(environment)),
    PRIMARY KEY(repository_id, environment)
);
INSERT INTO repository_agent_environments_marked(rowid,repository_id,environment)
    SELECT rowid,repository_id,environment FROM repository_agent_environments;
DROP TABLE repository_agent_environments;
ALTER TABLE repository_agent_environments_marked RENAME TO repository_agent_environments;

CREATE TABLE repository_moves_marked (
    repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    destination TEXT NOT NULL,
    source_id TEXT NOT NULL,
    destination_id TEXT NOT NULL,
    states TEXT NOT NULL CHECK (json_valid(states)),
    switched INTEGER NOT NULL DEFAULT 0 CHECK(switched IN (0, 1))
);
INSERT INTO repository_moves_marked(rowid,repository_id,source,destination,source_id,destination_id,states,switched)
    SELECT rowid,repository_id,source,destination,source_id,destination_id,states,switched FROM repository_moves;
DROP TABLE repository_moves;
ALTER TABLE repository_moves_marked RENAME TO repository_moves;

CREATE TABLE repository_removals_marked (
            repository_id TEXT PRIMARY KEY REFERENCES repositories(id) ON DELETE CASCADE,
            directory_id TEXT,
            deleting_files INTEGER NOT NULL DEFAULT 0 CHECK(deleting_files IN (0,1))
        , workspace_paths TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(workspace_paths)));
INSERT INTO repository_removals_marked(rowid,repository_id,directory_id,deleting_files,workspace_paths)
    SELECT rowid,repository_id,directory_id,deleting_files,workspace_paths FROM repository_removals;
DROP TABLE repository_removals;
ALTER TABLE repository_removals_marked RENAME TO repository_removals;

CREATE TABLE resource_pools_marked (
            scope TEXT NOT NULL, name TEXT NOT NULL, definition TEXT NOT NULL CHECK (json_valid(definition)), PRIMARY KEY(scope,name)
        );
INSERT INTO resource_pools_marked(rowid,scope,name,definition)
    SELECT rowid,scope,name,definition FROM resource_pools;
DROP TABLE resource_pools;
ALTER TABLE resource_pools_marked RENAME TO resource_pools;

CREATE TABLE reviews_marked (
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
INSERT INTO reviews_marked(id,workspace_id,target,opener,opener_id,agent,model,reviewer,state,failure,head,base,created_at,started_at,ended_at,summary,verdict,posted,cancelled_by,waits_for_recovery,session,target_url)
    SELECT id,workspace_id,target,opener,opener_id,agent,model,reviewer,state,failure,head,base,created_at,started_at,ended_at,summary,verdict,posted,cancelled_by,waits_for_recovery,session,target_url FROM reviews;
DROP TABLE reviews;
ALTER TABLE reviews_marked RENAME TO reviews;
CREATE INDEX reviews_workspace ON reviews(workspace_id, id);
CREATE UNIQUE INDEX reviews_active ON reviews(workspace_id)
    WHERE state IN ('queued','running');
CREATE UNIQUE INDEX reviews_pending ON reviews(workspace_id, opener, COALESCE(opener_id, ''))
    WHERE state='pending';

CREATE TABLE run_usage_marked (
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('ci_job','command','seed_build')),
    key TEXT NOT NULL CHECK (json_valid(key)),
    ended_at INTEGER NOT NULL,
    peak_memory INTEGER NOT NULL,
    duration INTEGER,
    whole INTEGER NOT NULL CHECK(whole IN (0,1)),
    oom_killed INTEGER NOT NULL CHECK(oom_killed IN (0,1))
, family TEXT CHECK (json_valid(family)));
INSERT INTO run_usage_marked(rowid,repository_id,kind,key,ended_at,peak_memory,duration,whole,oom_killed,family)
    SELECT rowid,repository_id,kind,key,ended_at,peak_memory,duration,whole,oom_killed,family FROM run_usage;
DROP TABLE run_usage;
ALTER TABLE run_usage_marked RENAME TO run_usage;
CREATE INDEX run_usage_runs ON run_usage(repository_id, kind, key, ended_at);
CREATE INDEX run_usage_families ON run_usage(repository_id, family, ended_at);

CREATE TABLE session_cleanup_marked (
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL,
    name TEXT NOT NULL,
    owner TEXT NOT NULL CHECK (json_valid(owner))
, origin TEXT CHECK (json_valid(origin)));
INSERT INTO session_cleanup_marked(rowid,id,host,name,owner,origin)
    SELECT rowid,id,host,name,owner,origin FROM session_cleanup;
DROP TABLE session_cleanup;
ALTER TABLE session_cleanup_marked RENAME TO session_cleanup;

CREATE TABLE shared_items_marked (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    hub_key TEXT NOT NULL,
    value TEXT CHECK (json_valid(value)),
    revision INTEGER NOT NULL,
    PRIMARY KEY(kind, key)
);
INSERT INTO shared_items_marked(rowid,kind,key,hub_key,value,revision)
    SELECT rowid,kind,key,hub_key,value,revision FROM shared_items;
DROP TABLE shared_items;
ALTER TABLE shared_items_marked RENAME TO shared_items;

CREATE TABLE simulator_clean_requests_marked (
    id INTEGER PRIMARY KEY AUTOINCREMENT, request_id TEXT NOT NULL UNIQUE,
    workspace_id TEXT NOT NULL, status TEXT NOT NULL, record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO simulator_clean_requests_marked(id,request_id,workspace_id,status,record)
    SELECT id,request_id,workspace_id,status,record FROM simulator_clean_requests;
DROP TABLE simulator_clean_requests;
ALTER TABLE simulator_clean_requests_marked RENAME TO simulator_clean_requests;
CREATE INDEX clean_requests_workspace ON simulator_clean_requests(workspace_id,id);

CREATE TABLE simulators_marked(
    id TEXT PRIMARY KEY, state TEXT NOT NULL, workspace_id TEXT, last_workspace_id TEXT,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO simulators_marked(rowid,id,state,workspace_id,last_workspace_id,record)
    SELECT rowid,id,state,workspace_id,last_workspace_id,record FROM simulators;
DROP TABLE simulators;
ALTER TABLE simulators_marked RENAME TO simulators;
CREATE INDEX simulators_effective_owner ON simulators(coalesce(workspace_id, last_workspace_id), id);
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

CREATE TABLE space_changes_marked (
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
INSERT INTO space_changes_marked(id,space_id,space_name,number,repository_id,author,kind,made_at,turn,execution_id,thread_id,commit_id,path,start,end,blob,size,before_start,removed,added,removed_count,added_count,latest_path,latest_start,latest_end,latest_blob,state)
    SELECT id,space_id,space_name,number,repository_id,author,kind,made_at,turn,execution_id,thread_id,commit_id,path,start,end,blob,size,before_start,removed,added,removed_count,added_count,latest_path,latest_start,latest_end,latest_blob,state FROM space_changes;
DROP TABLE space_changes;
ALTER TABLE space_changes_marked RENAME TO space_changes;
CREATE INDEX space_changes_thread ON space_changes(thread_id);
CREATE INDEX space_changes_repository ON space_changes(repository_id);

CREATE TABLE space_completion_marked (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    cause TEXT NOT NULL DEFAULT 'manual'
, error TEXT);
INSERT INTO space_completion_marked(rowid,space_id,record,cause,error)
    SELECT rowid,space_id,record,cause,error FROM space_completion;
DROP TABLE space_completion;
ALTER TABLE space_completion_marked RENAME TO space_completion;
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

CREATE TABLE space_conversions_marked (
    space_id TEXT PRIMARY KEY,
    target TEXT NOT NULL,
    preparation TEXT,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO space_conversions_marked(rowid,space_id,target,preparation,record)
    SELECT rowid,space_id,target,preparation,record FROM space_conversions;
DROP TABLE space_conversions;
ALTER TABLE space_conversions_marked RENAME TO space_conversions;

CREATE TABLE space_events_marked (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    space_id TEXT,
    kind TEXT NOT NULL,
    bulk INTEGER NOT NULL CHECK(bulk IN (0,1)),
    repository_id TEXT,
    child_id TEXT,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO space_events_marked(id,created_at,space_id,kind,bulk,repository_id,child_id,record)
    SELECT id,created_at,space_id,kind,bulk,repository_id,child_id,record FROM space_events;
DROP TABLE space_events;
ALTER TABLE space_events_marked RENAME TO space_events;
CREATE INDEX space_events_space ON space_events(space_id, bulk, id);
CREATE INDEX space_events_kind ON space_events(space_id, kind, id);
CREATE INDEX space_events_child ON space_events(child_id) WHERE child_id IS NOT NULL;
CREATE INDEX space_events_agents ON space_events(created_at)
    WHERE kind IN ('agent_started','agent_stopped','agent_exited');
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

CREATE TABLE space_files_marked (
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
INSERT INTO space_files_marked(id,space_id,space,parent_id,repository_id,source,name,path,bytes,created_at,attached_by,title,root_dir,session)
    SELECT id,space_id,space,parent_id,repository_id,source,name,path,bytes,created_at,attached_by,title,root_dir,session FROM space_files;
DROP TABLE space_files;
ALTER TABLE space_files_marked RENAME TO space_files;
CREATE INDEX space_files_space ON space_files(space_id, id);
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

CREATE TABLE space_item_activity_marked (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)), state TEXT,
    PRIMARY KEY(space_id,url)
);
INSERT INTO space_item_activity_marked(rowid,space_id,url,record,state)
    SELECT rowid,space_id,url,record,state FROM space_item_activity;
DROP TABLE space_item_activity;
ALTER TABLE space_item_activity_marked RENAME TO space_item_activity;

CREATE TABLE space_moves_marked (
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
INSERT INTO space_moves_marked(rowid,space_id,destination,destination_kind,ticket,carrying,unsaved,phase,checkpoints,saved_before,created_at,held_until)
    SELECT rowid,space_id,destination,destination_kind,ticket,carrying,unsaved,phase,checkpoints,saved_before,created_at,held_until FROM space_moves;
DROP TABLE space_moves;
ALTER TABLE space_moves_marked RENAME TO space_moves;

CREATE TABLE space_progress_marked (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    updated_at INTEGER NOT NULL,
    published_at INTEGER
);
INSERT INTO space_progress_marked(rowid,space_id,record,updated_at,published_at)
    SELECT rowid,space_id,record,updated_at,published_at FROM space_progress;
DROP TABLE space_progress;
ALTER TABLE space_progress_marked RENAME TO space_progress;

CREATE TABLE spaces_marked (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK(kind IN ('workspace','chat')),
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    number INTEGER UNIQUE,
    mode TEXT,
    narrowing TEXT CHECK (json_valid(narrowing)), created_at INTEGER NOT NULL DEFAULT 0,
    CHECK(repository_id IS NOT NULL OR kind='chat')
);
INSERT INTO spaces_marked(rowid,id,kind,repository_id,name,number,mode,narrowing,created_at)
    SELECT rowid,id,kind,repository_id,name,number,mode,narrowing,created_at FROM spaces;
DROP TABLE spaces;
ALTER TABLE spaces_marked RENAME TO spaces;
CREATE INDEX spaces_repository ON spaces(repository_id);
CREATE TRIGGER space_wake_timer_removed AFTER DELETE ON spaces BEGIN
    DELETE FROM space_wake_timers WHERE space_id=OLD.id;
END;
CREATE TRIGGER space_engagement_removed AFTER DELETE ON spaces BEGIN
    DELETE FROM space_engagement WHERE space_id=OLD.id;
END;
CREATE TRIGGER space_removed AFTER DELETE ON spaces BEGIN
    DELETE FROM space_parents WHERE space_id=OLD.id OR parent_id=OLD.id;
    DELETE FROM space_issue WHERE space_id=OLD.id;
    DELETE FROM pr_cleanup WHERE space_id=OLD.id;
    DELETE FROM space_items WHERE space_id=OLD.id;
    DELETE FROM pr_activity WHERE space_id=OLD.id;
    DELETE FROM space_item_activity WHERE space_id=OLD.id;
    DELETE FROM space_review WHERE space_id=OLD.id;
    DELETE FROM pending_updates WHERE space_id=OLD.id;
    DELETE FROM cleanup_grace WHERE space_id=OLD.id;
    DELETE FROM space_agent_state WHERE space_id=OLD.id;
    DELETE FROM space_progress WHERE space_id=OLD.id;
    DELETE FROM space_conversions WHERE space_id=OLD.id;
    DELETE FROM space_completion WHERE space_id=OLD.id;
    DELETE FROM space_turns WHERE space_id=OLD.id;
    DELETE FROM space_priority WHERE space_id=OLD.id;
    DELETE FROM space_sleep WHERE space_id=OLD.id;
    DELETE FROM alerts WHERE recipient_id=OLD.id;
    DELETE FROM space_pr_titles WHERE space_id=OLD.id;
    DELETE FROM space_turn_retries WHERE space_id=OLD.id;
    DELETE FROM gate_sessions WHERE space_id=OLD.id;
    DELETE FROM gate_verdicts WHERE space_id=OLD.id;
    DELETE FROM executions WHERE space_id=OLD.id;
    DELETE FROM agent_queue WHERE space_id=OLD.id;
    DELETE FROM agent_queue WHERE scope_space_id=OLD.id AND space_id IS NULL;
END;
CREATE TRIGGER thread_space_numbered AFTER UPDATE OF number ON spaces
WHEN OLD.number IS NOT NEW.number BEGIN
    UPDATE threads SET space_number=NEW.number WHERE space_id=NEW.id;
END;
CREATE TRIGGER thread_space_restored AFTER INSERT ON spaces
WHEN NEW.number IS NOT NULL BEGIN
    UPDATE threads SET space_number=NEW.number WHERE space_id=NEW.id;
END;
CREATE TRIGGER thread_space_removed AFTER DELETE ON spaces BEGIN
    UPDATE threads SET space_number=NULL WHERE space_id=OLD.id;
    DELETE FROM threads WHERE space_id=OLD.id
        AND NOT EXISTS (SELECT 1 FROM removed_spaces WHERE space_id=OLD.id);
END;
CREATE TRIGGER hub_package_states_removed AFTER DELETE ON spaces BEGIN
    DELETE FROM hub_package_states WHERE space_id=OLD.id;
END;
CREATE TRIGGER space_changes_space_removed AFTER DELETE ON spaces BEGIN
    DELETE FROM space_changes WHERE space_id=OLD.id AND thread_id IS NULL
        AND id NOT IN (SELECT change_id FROM thread_post_changes)
        AND NOT EXISTS (SELECT 1 FROM removed_spaces WHERE space_id=OLD.id);
    DELETE FROM space_change_numbers WHERE space_id=OLD.id
        AND NOT EXISTS (SELECT 1 FROM removed_spaces WHERE space_id=OLD.id)
        AND NOT EXISTS (SELECT 1 FROM space_changes WHERE space_id=OLD.id);
END;
CREATE TRIGGER agent_handoff_space_removed AFTER DELETE ON spaces BEGIN
    DELETE FROM agent_handoffs WHERE space_id=OLD.id
        AND NOT EXISTS (SELECT 1 FROM removed_spaces WHERE space_id=OLD.id);
END;
CREATE TRIGGER space_renamed AFTER UPDATE OF name ON spaces
WHEN NEW.name IS NOT OLD.name BEGIN
    SELECT journal_append('renamed', NEW.id, json_object());
END;
CREATE TRIGGER space_converted AFTER UPDATE OF kind ON spaces
WHEN NEW.kind IS NOT OLD.kind BEGIN
    SELECT journal_append('converted', NEW.id, json_object());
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
CREATE TRIGGER space_oom_kills_removed AFTER DELETE ON spaces BEGIN
    DELETE FROM agent_oom_kills WHERE space_id=OLD.id;
END;

CREATE TABLE thread_posts_marked (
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
, sender_number INTEGER, forwarded_name TEXT, forwarded_number INTEGER, ui TEXT CHECK (json_valid(ui)), answer TEXT CHECK (json_valid(answer)));
INSERT INTO thread_posts_marked(id,thread_id,created_at,side,sender,sender_id,sender_name,text,in_chat,forwards,forwarded_to,alert_id,sender_number,forwarded_name,forwarded_number,ui,answer)
    SELECT id,thread_id,created_at,side,sender,sender_id,sender_name,text,in_chat,forwards,forwarded_to,alert_id,sender_number,forwarded_name,forwarded_number,ui,answer FROM thread_posts;
DROP TABLE thread_posts;
ALTER TABLE thread_posts_marked RENAME TO thread_posts;
CREATE INDEX thread_posts_thread ON thread_posts(thread_id, id);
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

CREATE TABLE threads_marked (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    space_number INTEGER,
    number INTEGER NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    opener TEXT NOT NULL CHECK(opener IN ('user','space','shoal')),
    holder_id TEXT,
    outcome TEXT,
    resolved_by TEXT CHECK(resolved_by IN ('user','space','shoal')),
    resolver_id TEXT,
    resolved_at INTEGER, severity TEXT CHECK(severity IN ('blocker','should-fix','nit')), review_id INTEGER, holder_name TEXT, holder_number INTEGER, held INTEGER NOT NULL DEFAULT 0 CHECK(held IN (0,1)), opener_id TEXT, opener_name TEXT, opener_number INTEGER, cause TEXT, outcome_details TEXT CHECK (json_valid(outcome_details)),
    CHECK((outcome IS NULL) = (resolved_by IS NULL)
        AND (outcome IS NULL) = (resolved_at IS NULL))
);
INSERT INTO threads_marked(id,space_id,space_number,number,kind,name,created_at,opener,holder_id,outcome,resolved_by,resolver_id,resolved_at,severity,review_id,holder_name,holder_number,held,opener_id,opener_name,opener_number,cause,outcome_details)
    SELECT id,space_id,space_number,number,kind,name,created_at,opener,holder_id,outcome,resolved_by,resolver_id,resolved_at,severity,review_id,holder_name,holder_number,held,opener_id,opener_name,opener_number,cause,outcome_details FROM threads;
DROP TABLE threads;
ALTER TABLE threads_marked RENAME TO threads;
CREATE UNIQUE INDEX threads_number ON threads(space_number, number);
CREATE INDEX threads_space ON threads(space_id, id);
CREATE INDEX threads_holder ON threads(holder_id);
CREATE INDEX threads_review ON threads(review_id) WHERE review_id IS NOT NULL;
CREATE INDEX threads_opener ON threads(opener_id) WHERE opener_id IS NOT NULL;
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

CREATE TABLE trigger_runs_marked (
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
);
INSERT INTO trigger_runs_marked(id,scope,name,at,origin,outcome,reason,space_id,queue_entry,launch)
    SELECT id,scope,name,at,origin,outcome,reason,space_id,queue_entry,launch FROM trigger_runs;
DROP TABLE trigger_runs;
ALTER TABLE trigger_runs_marked RENAME TO trigger_runs;
CREATE INDEX trigger_runs_by_trigger ON trigger_runs(scope, name, id);

CREATE TABLE waiting_preparations_marked (
    workspace_id TEXT PRIMARY KEY REFERENCES workspaces(id) ON DELETE CASCADE,
    steps TEXT NOT NULL CHECK (json_valid(steps)),
    env TEXT CHECK (json_valid(env)),
    scope_space_id TEXT,
    for_agent INTEGER NOT NULL,
    waits TEXT NOT NULL CHECK (json_valid(waits))
);
INSERT INTO waiting_preparations_marked(rowid,workspace_id,steps,env,scope_space_id,for_agent,waits)
    SELECT rowid,workspace_id,steps,env,scope_space_id,for_agent,waits FROM waiting_preparations;
DROP TABLE waiting_preparations;
ALTER TABLE waiting_preparations_marked RENAME TO waiting_preparations;

CREATE TABLE workspaces_marked (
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
    disposable INTEGER NOT NULL DEFAULT 0 CHECK(disposable IN (0,1)),
    copied_from TEXT,
    copied_from_checkpoint INTEGER,
    starting_checkpoint INTEGER,
    starting_index TEXT
, pending_plan TEXT
        CHECK(pending_plan IS NOT NULL OR (base_commit IS NOT NULL AND git_dir IS NOT NULL))
        CHECK(base_ref IS NULL OR base_commit IS NOT NULL) CHECK (json_valid(pending_plan)), lifecycle_generation INTEGER NOT NULL DEFAULT 0, pending_source TEXT, pending_checkpoint INTEGER);
INSERT INTO workspaces_marked(rowid,id,path,branch,state,error,base_commit,base_ref,git_dir,setup_finished,observed_branch,base_workspace_id,active_at,start_commit,made_for,setup_skipped,disposable,copied_from,copied_from_checkpoint,starting_checkpoint,starting_index,pending_plan,lifecycle_generation,pending_source,pending_checkpoint)
    SELECT rowid,id,path,branch,state,error,base_commit,base_ref,git_dir,setup_finished,observed_branch,base_workspace_id,active_at,start_commit,made_for,setup_skipped,disposable,copied_from,copied_from_checkpoint,starting_checkpoint,starting_index,pending_plan,lifecycle_generation,pending_source,pending_checkpoint FROM workspaces;
DROP TABLE workspaces;
ALTER TABLE workspaces_marked RENAME TO workspaces;
CREATE INDEX workspaces_base ON workspaces(base_workspace_id);
CREATE TRIGGER workspace_restart_removed AFTER DELETE ON workspaces
WHEN OLD.id NOT IN (SELECT id FROM chats) BEGIN
    DELETE FROM agent_restarts WHERE space_id=OLD.id;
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

PRAGMA legacy_alter_table=OFF;
DELETE FROM sqlite_sequence WHERE name IN ('agent_handoffs','agent_queue','alerts','reviews','simulator_clean_requests','space_changes','space_events','space_files','thread_posts','threads','trigger_runs');
INSERT INTO sqlite_sequence(name,seq) SELECT name,seq FROM kept_sequences;
DROP TABLE kept_sequences;
