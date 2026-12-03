-- Each recorded move becomes an operation of the spaces' operations table:
-- its state is its phase, and its record holds its destination with the
-- kind a column held, and what its other columns held, leaving out what
-- is empty. The spaces each move takes name its operation.
INSERT INTO space_operations(subject, kind, state, record, created_at)
    SELECT space_id, 'move', phase,
        json_patch(
            json_object(
                'destination', json_set(destination, '$.kind', destination_kind),
                'ticket', ticket,
                'carrying', json(carrying),
                'unsaved', json(unsaved)),
            json_object(
                'checkpoints', CASE WHEN checkpoints = '{}' THEN NULL ELSE json(checkpoints) END,
                'saved_before', CASE WHEN saved_before = '{}' THEN NULL ELSE json(saved_before) END,
                'held_until', held_until)),
        created_at
    FROM space_moves
    ORDER BY rowid;

CREATE TABLE moving_spaces_by_operation (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    operation_id INTEGER NOT NULL REFERENCES space_operations(id) ON DELETE CASCADE,
    PRIMARY KEY(space_id, operation_id)
);
INSERT INTO moving_spaces_by_operation(space_id, operation_id)
    SELECT moving_spaces.space_id, space_operations.id
    FROM moving_spaces
    JOIN space_operations ON space_operations.subject = moving_spaces.move_id
        AND space_operations.kind = 'move';
DROP TABLE moving_spaces;
ALTER TABLE moving_spaces_by_operation RENAME TO moving_spaces;
CREATE INDEX moving_spaces_operation ON moving_spaces(operation_id);

DROP TABLE space_moves;
