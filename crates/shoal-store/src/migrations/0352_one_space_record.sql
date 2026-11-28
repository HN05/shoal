-- A space is one record: it has a worktree exactly when it has a
-- `workspaces` row, so `spaces` drops the kind it kept beside that row. What
-- a chat's own row held, the workspace whose worktree it runs in and the
-- `root_dir` it started in, moves to columns of `spaces`, and the `chats`
-- table goes. Dropping a column a CHECK reads takes a rebuild, which drops
-- the table's triggers, so they are made again here.
CREATE TABLE spaces_one (
    id TEXT PRIMARY KEY,
    repository_id TEXT REFERENCES repositories(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    number INTEGER UNIQUE,
    mode TEXT,
    narrowing TEXT CHECK (json_valid(narrowing)),
    created_at INTEGER NOT NULL DEFAULT 0,
    within_id TEXT REFERENCES workspaces(id),
    root_dir TEXT,
    CHECK(within_id IS NULL OR root_dir IS NULL)
);
INSERT INTO spaces_one(id,repository_id,name,number,mode,narrowing,created_at,within_id,root_dir)
    SELECT spaces.id,spaces.repository_id,spaces.name,spaces.number,spaces.mode,
        spaces.narrowing,spaces.created_at,chats.workspace_id,chats.root_dir
    FROM spaces LEFT JOIN chats USING(id);
DROP TABLE chats;
-- Other tables' triggers name the spaces, which the rename leaves to name
-- the rebuilt table.
PRAGMA legacy_alter_table=ON;
DROP TABLE spaces;
ALTER TABLE spaces_one RENAME TO spaces;
PRAGMA legacy_alter_table=OFF;
CREATE INDEX spaces_repository ON spaces(repository_id);
CREATE INDEX spaces_within ON spaces(within_id);

-- A conversion's record keeps the columns the chat had, by name.
UPDATE space_conversions
    SET record=json_set(json_remove(record,'$.chat.workspace_id'),
        '$.chat.within_id',json_extract(record,'$.chat.workspace_id'))
    WHERE json_type(record,'$.chat.workspace_id') IS NOT NULL;

DROP TRIGGER workspace_restart_removed;
CREATE TRIGGER space_restart_removed AFTER DELETE ON spaces BEGIN
    DELETE FROM agent_restarts WHERE space_id=OLD.id;
END;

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
