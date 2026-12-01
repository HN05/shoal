-- The rows a space has in other crates' tables go with its record through
-- an `ON DELETE CASCADE` foreign key to `spaces`, which replaces the
-- triggers that deleted them. Adding a foreign key takes a rebuild, which
-- drops each table's indexes and triggers, so they are made again here,
-- and keeps the last number of a table that numbers its rows.
--
-- The keys are checked at commit, so a transaction may record a space's
-- rows before the space, as a creation that names the space's parent in
-- its journal does.
--
-- A space's parent may run on another machine, so `parent_id` takes no
-- foreign key. A queued launch loses the space that queued it only while
-- it has recorded no space of its own: `launch_scope_id` names that space
-- only then.
DROP TRIGGER space_removed;
DROP TRIGGER space_restart_removed;
DROP TRIGGER space_wake_timer_removed;
DROP TRIGGER space_engagement_removed;
DROP TRIGGER space_oom_kills_removed;
DROP TRIGGER hub_package_states_removed;

-- Other tables' triggers name the rebuilt tables, which the renames leave
-- to name the rebuilt ones.
PRAGMA legacy_alter_table=ON;

CREATE TABLE space_parents_cascade (
    space_id TEXT PRIMARY KEY,
    parent_id TEXT NOT NULL,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_parents_cascade(space_id,parent_id)
    SELECT space_id,parent_id FROM space_parents;
DROP TABLE space_parents;
ALTER TABLE space_parents_cascade RENAME TO space_parents;
CREATE INDEX space_parents_parent ON space_parents(parent_id);
CREATE TRIGGER space_parent_set AFTER INSERT ON space_parents BEGIN
    SELECT journal_append('parent_changed', NEW.space_id,
        json_object('parent_id', NEW.parent_id));
END;
CREATE TRIGGER space_parent_changed AFTER UPDATE OF parent_id ON space_parents
WHEN NEW.parent_id IS NOT OLD.parent_id BEGIN
    SELECT journal_append('parent_changed', NEW.space_id,
        json_object('parent_id', NEW.parent_id));
END;
CREATE TRIGGER space_parent_cleared AFTER DELETE ON space_parents BEGIN
    SELECT journal_append('parent_changed', OLD.space_id, json_object('parent_id', NULL));
END;

CREATE TABLE space_issue_cascade (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    error TEXT,
    title TEXT, assignee TEXT, linked_by TEXT,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_issue_cascade(space_id,url,error,title,assignee,linked_by)
    SELECT space_id,url,error,title,assignee,linked_by FROM space_issue;
DROP TABLE space_issue;
ALTER TABLE space_issue_cascade RENAME TO space_issue;

CREATE TABLE pr_cleanup_cascade (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO pr_cleanup_cascade(space_id,record)
    SELECT space_id,record FROM pr_cleanup;
DROP TABLE pr_cleanup;
ALTER TABLE pr_cleanup_cascade RENAME TO pr_cleanup;

CREATE TABLE space_items_cascade (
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
INSERT INTO space_items_cascade(space_id,relation,kind,url,title,created_at)
    SELECT space_id,relation,kind,url,title,created_at FROM space_items;
DROP TABLE space_items;
ALTER TABLE space_items_cascade RENAME TO space_items;

CREATE TABLE pr_activity_cascade (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)), state TEXT,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO pr_activity_cascade(space_id,url,record,state)
    SELECT space_id,url,record,state FROM pr_activity;
DROP TABLE pr_activity;
ALTER TABLE pr_activity_cascade RENAME TO pr_activity;

CREATE TABLE space_item_activity_cascade (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)), state TEXT,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_item_activity_cascade(space_id,url,record,state)
    SELECT space_id,url,record,state FROM space_item_activity;
DROP TABLE space_item_activity;
ALTER TABLE space_item_activity_cascade RENAME TO space_item_activity;

CREATE TABLE space_review_cascade (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    kind TEXT CHECK(kind IN ('issue','pr')),
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY(space_id,url),
    CHECK((url='') = (kind IS NULL)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_review_cascade(space_id,url,kind,created_at)
    SELECT space_id,url,kind,created_at FROM space_review;
DROP TABLE space_review;
ALTER TABLE space_review_cascade RENAME TO space_review;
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

CREATE TABLE pending_updates_cascade (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    updates TEXT NOT NULL CHECK (json_valid(updates)),
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO pending_updates_cascade(space_id,url,updates)
    SELECT space_id,url,updates FROM pending_updates;
DROP TABLE pending_updates;
ALTER TABLE pending_updates_cascade RENAME TO pending_updates;

CREATE TABLE cleanup_grace_cascade (
    space_id TEXT PRIMARY KEY,
    cleanup_at INTEGER NOT NULL,
    claimed INTEGER NOT NULL CHECK(claimed IN (0, 1)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO cleanup_grace_cascade(space_id,cleanup_at,claimed)
    SELECT space_id,cleanup_at,claimed FROM cleanup_grace;
DROP TABLE cleanup_grace;
ALTER TABLE cleanup_grace_cascade RENAME TO cleanup_grace;

CREATE TABLE space_agent_state_cascade (
    space_id TEXT PRIMARY KEY,
    state TEXT NOT NULL CHECK(state IN ('working','waiting','idle')),
    execution_id TEXT REFERENCES executions(id) ON DELETE CASCADE,
    since INTEGER NOT NULL,
    prompt_cache_expires_at INTEGER
, turn INTEGER NOT NULL DEFAULT 0, interrupted INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_agent_state_cascade(space_id,state,execution_id,since,prompt_cache_expires_at,turn,interrupted)
    SELECT space_id,state,execution_id,since,prompt_cache_expires_at,turn,interrupted FROM space_agent_state;
DROP TABLE space_agent_state;
ALTER TABLE space_agent_state_cascade RENAME TO space_agent_state;
CREATE INDEX space_agent_state_execution ON space_agent_state(execution_id);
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

CREATE TABLE space_progress_cascade (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    updated_at INTEGER NOT NULL,
    published_at INTEGER,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_progress_cascade(space_id,record,updated_at,published_at)
    SELECT space_id,record,updated_at,published_at FROM space_progress;
DROP TABLE space_progress;
ALTER TABLE space_progress_cascade RENAME TO space_progress;

CREATE TABLE space_conversions_cascade (
    space_id TEXT PRIMARY KEY,
    target TEXT NOT NULL,
    preparation TEXT,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_conversions_cascade(space_id,target,preparation,record)
    SELECT space_id,target,preparation,record FROM space_conversions;
DROP TABLE space_conversions;
ALTER TABLE space_conversions_cascade RENAME TO space_conversions;

CREATE TABLE space_completion_cascade (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record)),
    cause TEXT NOT NULL DEFAULT 'manual'
, error TEXT,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_completion_cascade(space_id,record,cause,error)
    SELECT space_id,record,cause,error FROM space_completion;
DROP TABLE space_completion;
ALTER TABLE space_completion_cascade RENAME TO space_completion;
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

CREATE TABLE space_turns_cascade (
    space_id TEXT PRIMARY KEY,
    turn INTEGER NOT NULL,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_turns_cascade(space_id,turn)
    SELECT space_id,turn FROM space_turns;
DROP TABLE space_turns;
ALTER TABLE space_turns_cascade RENAME TO space_turns;

CREATE TABLE space_priority_cascade (
    space_id TEXT PRIMARY KEY,
    priority INTEGER NOT NULL CHECK(priority BETWEEN 0 AND 100),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_priority_cascade(space_id,priority)
    SELECT space_id,priority FROM space_priority;
DROP TABLE space_priority;
ALTER TABLE space_priority_cascade RENAME TO space_priority;

CREATE TABLE space_sleep_cascade (
    space_id TEXT PRIMARY KEY,
    sleep TEXT NOT NULL CHECK(sleep IN ('turn','permanent')),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_sleep_cascade(space_id,sleep)
    SELECT space_id,sleep FROM space_sleep;
DROP TABLE space_sleep;
ALTER TABLE space_sleep_cascade RENAME TO space_sleep;

CREATE TABLE alerts_cascade (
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
    read INTEGER NOT NULL DEFAULT 0 CHECK(read IN (0,1)), in_chat INTEGER NOT NULL DEFAULT 0 CHECK(in_chat IN (0,1)), relayed_files TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(relayed_files)), seq INTEGER,
    CHECK(sender <> 'space' OR space_id IS NOT NULL),
    FOREIGN KEY(recipient_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO alerts_cascade(id,created_at,kind,sender,recipient_id,space,space_id,subject,message,wakes,for_user,read,in_chat,relayed_files,seq)
    SELECT id,created_at,kind,sender,recipient_id,space,space_id,subject,message,wakes,for_user,read,in_chat,relayed_files,seq FROM alerts;
DELETE FROM sqlite_sequence WHERE name='alerts_cascade';
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'alerts_cascade', seq FROM sqlite_sequence WHERE name='alerts';
DROP TABLE alerts;
ALTER TABLE alerts_cascade RENAME TO alerts;
CREATE INDEX alerts_unread ON alerts(recipient_id, read, id);
CREATE UNIQUE INDEX alerts_by_seq ON alerts(seq);
CREATE TRIGGER alert_places AFTER INSERT ON alerts BEGIN
    UPDATE alert_sequence SET last=last+1;
    UPDATE alerts SET seq=(SELECT last FROM alert_sequence) WHERE id=NEW.id;
END;

CREATE TABLE space_pr_titles_cascade (
    space_id TEXT NOT NULL,
    url TEXT NOT NULL,
    title TEXT NOT NULL,
    PRIMARY KEY(space_id,url),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_pr_titles_cascade(space_id,url,title)
    SELECT space_id,url,title FROM space_pr_titles;
DROP TABLE space_pr_titles;
ALTER TABLE space_pr_titles_cascade RENAME TO space_pr_titles;

CREATE TABLE space_turn_retries_cascade (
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
INSERT INTO space_turn_retries_cascade(space_id,execution_id,failure,attempt,due_at,delivered,resets_at)
    SELECT space_id,execution_id,failure,attempt,due_at,delivered,resets_at FROM space_turn_retries;
DROP TABLE space_turn_retries;
ALTER TABLE space_turn_retries_cascade RENAME TO space_turn_retries;
CREATE INDEX space_turn_retries_execution ON space_turn_retries(execution_id);

CREATE TABLE gate_sessions_cascade (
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
INSERT INTO gate_sessions_cascade(space_id,subject,agent,rules,session,seen,updated_at)
    SELECT space_id,subject,agent,rules,session,seen,updated_at FROM gate_sessions;
DROP TABLE gate_sessions;
ALTER TABLE gate_sessions_cascade RENAME TO gate_sessions;

CREATE TABLE gate_verdicts_cascade (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    action TEXT NOT NULL,
    verdict TEXT NOT NULL CHECK(verdict IN ('allow','deny','escalate','failed')),
    reason TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO gate_verdicts_cascade(id,space_id,action,verdict,reason,created_at)
    SELECT id,space_id,action,verdict,reason,created_at FROM gate_verdicts;
DELETE FROM sqlite_sequence WHERE name='gate_verdicts_cascade';
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'gate_verdicts_cascade', seq FROM sqlite_sequence WHERE name='gate_verdicts';
DROP TABLE gate_verdicts;
ALTER TABLE gate_verdicts_cascade RENAME TO gate_verdicts;
CREATE INDEX gate_verdicts_action ON gate_verdicts(space_id, action);

CREATE TABLE executions_cascade (
            id TEXT PRIMARY KEY, space_id TEXT NOT NULL, state TEXT NOT NULL
        , wrapper TEXT CHECK (json_valid(wrapper)), child TEXT CHECK (json_valid(child)), group_id INTEGER, scope_token TEXT, origin TEXT CHECK (json_valid(origin)), agent TEXT, agent_execution TEXT, model TEXT, effort TEXT, mode TEXT, narrowing TEXT CHECK (json_valid(narrowing)), origin_host TEXT, origin_place TEXT, origin_instance TEXT,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO executions_cascade(id,space_id,state,wrapper,child,group_id,scope_token,origin,agent,agent_execution,model,effort,mode,narrowing,origin_host,origin_place,origin_instance)
    SELECT id,space_id,state,wrapper,child,group_id,scope_token,origin,agent,agent_execution,model,effort,mode,narrowing,origin_host,origin_place,origin_instance FROM executions;
DROP TABLE executions;
ALTER TABLE executions_cascade RENAME TO executions;
CREATE INDEX executions_space ON executions(space_id);
CREATE TRIGGER space_turn_retry_execution_ended AFTER DELETE ON executions BEGIN
    DELETE FROM space_turn_retries WHERE execution_id=OLD.id
        AND NOT EXISTS (SELECT 1 FROM agent_queue WHERE execution_id=OLD.id);
END;

CREATE TABLE agent_queue_cascade (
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
INSERT INTO agent_queue_cascade(seq,id,kind,repository_id,name,agent,issue_title,plan,env,execution_id,state,created_at,seen_at,space_id,base_branch,automatic,job,handle,mode,narrowing,scope_space_id,priority,stop_reason,wakes_when,issue_labels,source,starts_at_once)
    SELECT seq,id,kind,repository_id,name,agent,issue_title,plan,env,execution_id,state,created_at,seen_at,space_id,base_branch,automatic,job,handle,mode,narrowing,scope_space_id,priority,stop_reason,wakes_when,issue_labels,source,starts_at_once FROM agent_queue;
DELETE FROM sqlite_sequence WHERE name='agent_queue_cascade';
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'agent_queue_cascade', seq FROM sqlite_sequence WHERE name='agent_queue';
DROP TABLE agent_queue;
ALTER TABLE agent_queue_cascade RENAME TO agent_queue;
CREATE UNIQUE INDEX agent_queue_job_handles ON agent_queue(repository_id, handle)
    WHERE kind = 'job';
CREATE INDEX agent_queue_scopes ON agent_queue(scope_space_id);
CREATE INDEX agent_queue_space ON agent_queue(space_id);
CREATE TRIGGER space_turn_retry_restore_ended AFTER DELETE ON agent_queue
WHEN OLD.execution_id IS NOT NULL BEGIN
    DELETE FROM space_turn_retries WHERE execution_id=OLD.execution_id AND delivered=0
        AND NOT EXISTS (SELECT 1 FROM executions WHERE id=OLD.execution_id);
END;

CREATE TABLE agent_restarts_cascade (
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
INSERT INTO agent_restarts_cascade(space_id,restart,asked_by,recorded_at,generation,execution,begun)
    SELECT space_id,restart,asked_by,recorded_at,generation,execution,begun FROM agent_restarts;
DROP TABLE agent_restarts;
ALTER TABLE agent_restarts_cascade RENAME TO agent_restarts;

CREATE TABLE space_wake_timers_cascade (
    space_id TEXT PRIMARY KEY,
    due_at INTEGER NOT NULL,
    message TEXT,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_wake_timers_cascade(space_id,due_at,message)
    SELECT space_id,due_at,message FROM space_wake_timers;
DROP TABLE space_wake_timers;
ALTER TABLE space_wake_timers_cascade RENAME TO space_wake_timers;

CREATE TABLE space_engagement_cascade (
    space_id TEXT PRIMARY KEY,
    interacted_at INTEGER,
    turn_ended_at INTEGER,
    previous_turn_ended_at INTEGER,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_engagement_cascade(space_id,interacted_at,turn_ended_at,previous_turn_ended_at)
    SELECT space_id,interacted_at,turn_ended_at,previous_turn_ended_at FROM space_engagement;
DROP TABLE space_engagement;
ALTER TABLE space_engagement_cascade RENAME TO space_engagement;

CREATE TABLE agent_oom_kills_cascade (
    space_id TEXT PRIMARY KEY,
    kills INTEGER NOT NULL CHECK(kills > 0),
    killed_at INTEGER NOT NULL,
    execution_id TEXT NOT NULL,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
) WITHOUT ROWID;
INSERT INTO agent_oom_kills_cascade(space_id,kills,killed_at,execution_id)
    SELECT space_id,kills,killed_at,execution_id FROM agent_oom_kills;
DROP TABLE agent_oom_kills;
ALTER TABLE agent_oom_kills_cascade RENAME TO agent_oom_kills;

CREATE TABLE hub_package_states_cascade (
    space_id TEXT PRIMARY KEY,
    sent TEXT,
    tried_at INTEGER,
    unsent_since INTEGER,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO hub_package_states_cascade(space_id,sent,tried_at,unsent_since)
    SELECT space_id,sent,tried_at,unsent_since FROM hub_package_states;
DROP TABLE hub_package_states;
ALTER TABLE hub_package_states_cascade RENAME TO hub_package_states;

PRAGMA legacy_alter_table=OFF;
