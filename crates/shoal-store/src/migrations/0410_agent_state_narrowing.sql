-- A space's last turn state keeps in core only what core's triggers and
-- reads name: the state and the execution that reported it. Its start,
-- prompt cache and interrupt move to the agents schema's agent_states,
-- keyed on the core row.
PRAGMA legacy_alter_table=ON;

CREATE TABLE agent_states (
    space_id TEXT PRIMARY KEY REFERENCES space_agent_state(space_id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO agent_states(space_id,record) SELECT space_id,record FROM space_agent_state;

CREATE TABLE space_agent_state_narrow (
    space_id TEXT PRIMARY KEY,
    state TEXT NOT NULL CHECK(state IN ('working','waiting','idle')),
    execution_id TEXT REFERENCES executions(id) ON DELETE CASCADE,
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO space_agent_state_narrow(space_id,state,execution_id)
    SELECT space_id,state,execution_id FROM space_agent_state;
DROP TABLE space_agent_state;
ALTER TABLE space_agent_state_narrow RENAME TO space_agent_state;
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
