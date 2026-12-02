-- A thread's state takes the key of its core row, which holds its number,
-- and goes with it.
PRAGMA legacy_alter_table=ON;

CREATE TABLE thread_states_keyed (
    id INTEGER PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    opener TEXT NOT NULL CHECK(opener IN ('user','space','shoal')),
    holder_id TEXT NOT NULL,
    outcome TEXT,
    resolved_by TEXT CHECK(resolved_by IN ('user','space','shoal')),
    resolver_id TEXT,
    resolved_at INTEGER,
    severity TEXT CHECK(severity IN ('blocker','should-fix','nit')),
    review_id INTEGER,
    holder_name TEXT,
    holder_number INTEGER,
    held INTEGER NOT NULL DEFAULT 0 CHECK(held IN (0,1)),
    opener_id TEXT,
    opener_name TEXT,
    opener_number INTEGER,
    cause TEXT,
    outcome_details TEXT CHECK (json_valid(outcome_details)),
    CHECK((outcome IS NULL) = (resolved_by IS NULL)
        AND (outcome IS NULL) = (resolved_at IS NULL))
);
INSERT INTO thread_states_keyed(id,space_id,kind,name,created_at,opener,holder_id,outcome,
        resolved_by,resolver_id,resolved_at,severity,review_id,holder_name,holder_number,held,
        opener_id,opener_name,opener_number,cause,outcome_details)
    SELECT id,space_id,kind,name,created_at,opener,holder_id,outcome,resolved_by,resolver_id,
        resolved_at,severity,review_id,holder_name,holder_number,held,opener_id,opener_name,
        opener_number,cause,outcome_details
    FROM thread_states;
DROP TABLE thread_states;
ALTER TABLE thread_states_keyed RENAME TO thread_states;
DELETE FROM sqlite_sequence WHERE name='thread_states';
CREATE INDEX thread_states_space ON thread_states(space_id, id);
CREATE INDEX thread_states_holder ON thread_states(holder_id);
CREATE INDEX thread_states_review ON thread_states(review_id) WHERE review_id IS NOT NULL;
CREATE INDEX thread_states_opener ON thread_states(opener_id) WHERE opener_id IS NOT NULL;

CREATE TRIGGER space_changes_resolved AFTER UPDATE OF outcome ON thread_states
WHEN NEW.outcome IS NOT NULL BEGIN
    DELETE FROM space_current_thread WHERE thread_id=NEW.id;
END;

CREATE TRIGGER space_changes_parties_changed AFTER UPDATE OF holder_id,space_id ON thread_states
BEGIN
    DELETE FROM space_current_thread WHERE thread_id=NEW.id
        AND space_id IS NOT NEW.holder_id AND space_id IS NOT NEW.space_id;
END;

PRAGMA legacy_alter_table=OFF;
