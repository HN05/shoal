-- An execution keeps its space and state in columns and the rest that other
-- subsystems read in one record: its processes, where it runs, with the
-- host, ID and instance its place kept apart, and its agent. The scope token
-- and the agent execution, which only shoal-agents reads, move to its
-- execution_registrations.
PRAGMA legacy_alter_table=ON;

CREATE TABLE execution_registrations (
    execution_id TEXT PRIMARY KEY REFERENCES executions(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);
INSERT INTO execution_registrations(execution_id,record)
    SELECT id,json_patch('{}',json_object('scope_token',scope_token,
            'agent_execution',agent_execution))
        FROM executions WHERE scope_token IS NOT NULL OR agent_execution IS NOT NULL;

CREATE TABLE executions_record (
    id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL,
    state TEXT NOT NULL,
    record TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(record)),
    FOREIGN KEY(space_id) REFERENCES spaces(id) ON DELETE CASCADE
        DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO executions_record(id,space_id,state,record)
    SELECT id,space_id,state,json_patch('{}',json_object(
            'wrapper',json(wrapper),
            'child',json(child),
            'group_id',group_id,
            'origin',iif(origin IS NULL,NULL,json_patch(json(origin),json_object(
                'host',origin_host,'place',origin_place,'instance',origin_instance))),
            'agent',agent,
            'model',model,
            'effort',effort,
            'mode',mode,
            'narrowing',json(narrowing)))
        FROM executions ORDER BY rowid;
DROP TABLE executions;
ALTER TABLE executions_record RENAME TO executions;
CREATE INDEX executions_space ON executions(space_id);

CREATE TRIGGER space_turn_retry_execution_ended AFTER DELETE ON executions BEGIN
    DELETE FROM space_turn_retries WHERE execution_id=OLD.id
        AND NOT EXISTS (SELECT 1 FROM agent_queue WHERE execution_id=OLD.id);
END;

PRAGMA legacy_alter_table=OFF;
