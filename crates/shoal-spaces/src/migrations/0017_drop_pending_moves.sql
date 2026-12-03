-- A move that waits for its agent's turn is the first state of the move's
-- operation in core's spaces' operations table, which a migration of this
-- schema does not write. A move that waited across this release's
-- upgrade does not start; its agent asks for it again.
DROP TABLE pending_moves;
