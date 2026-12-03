-- The spaces a removal leaves below a space that lives on elsewhere go
-- with that space's row, once the transaction that ends it here linked them
-- to it again. A row whose space is gone already loses its link, since
-- this schema's migrations do not write core's tree.
CREATE TABLE moved_parents_new (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    parent_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE
);
INSERT INTO moved_parents_new(space_id, parent_id)
    SELECT space_id, parent_id FROM moved_parents
    WHERE parent_id IN (SELECT id FROM spaces);
DROP TABLE moved_parents;
ALTER TABLE moved_parents_new RENAME TO moved_parents;
CREATE INDEX moved_parents_parent ON moved_parents(parent_id);
