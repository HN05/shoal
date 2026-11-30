-- The spaces each recorded move takes: the moved space and the spaces it
-- carries, which a query reads to hold back their agents. The migration
-- fills it from the moves recorded before.
CREATE TABLE moving_spaces (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    move_id TEXT NOT NULL REFERENCES space_moves(space_id) ON DELETE CASCADE,
    PRIMARY KEY(space_id, move_id)
);

CREATE INDEX moving_spaces_move ON moving_spaces(move_id);
