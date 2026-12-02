-- A space's last turn state keeps its start, prompt cache and interrupt in
-- a record, and its turn count lives in space_turns alone, which each turn
-- start counts in, so no trigger keeps the count when the state goes.
PRAGMA legacy_alter_table=ON;

INSERT INTO space_turns(space_id,turn)
    SELECT space_id,turn FROM space_agent_state WHERE space_id IN (SELECT id FROM spaces)
    ON CONFLICT(space_id) DO UPDATE SET turn=max(turn,excluded.turn);
DROP TRIGGER space_agent_state_turn_kept;

CREATE TABLE space_agent_state_record (
    space_id TEXT PRIMARY KEY,
    state TEXT NOT NULL CHECK(state IN ('working','waiting','idle')),
    execution_id TEXT REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_agent_state_record(space_id,state,execution_id,record)
    SELECT space_id,state,execution_id,
            json_patch('{}',json_object('since',since,
                'prompt_cache_expires_at',prompt_cache_expires_at,
                'interrupted',iif(interrupted,json('true'),NULL)))
        FROM space_agent_state;
DROP TABLE space_agent_state;
ALTER TABLE space_agent_state_record RENAME TO space_agent_state;
CREATE INDEX space_agent_state_execution ON space_agent_state(execution_id);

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

PRAGMA legacy_alter_table=OFF;
