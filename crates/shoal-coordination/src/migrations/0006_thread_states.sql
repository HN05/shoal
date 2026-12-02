-- A thread's state takes the key of its core row, which holds its number,
-- and goes with it. It keeps in a record each value no constraint or index
-- names: its kind, name and opening time, the names its parties had and
-- who resolved it. A closing's cause joins what else its outcome says.
PRAGMA legacy_alter_table=ON;

CREATE TABLE thread_states_record (
    id INTEGER PRIMARY KEY REFERENCES threads(id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,
    opener TEXT NOT NULL CHECK(opener IN ('user','space','shoal')),
    opener_id TEXT,
    holder_id TEXT NOT NULL,
    held INTEGER NOT NULL DEFAULT 0 CHECK(held IN (0,1)),
    severity TEXT CHECK(severity IN ('blocker','should-fix','nit')),
    review_id INTEGER,
    outcome TEXT,
    resolved_by TEXT CHECK(resolved_by IN ('user','space','shoal')),
    resolved_at INTEGER,
    outcome_details TEXT CHECK (json_valid(outcome_details)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK((outcome IS NULL) = (resolved_by IS NULL)
        AND (outcome IS NULL) = (resolved_at IS NULL))
);
INSERT INTO thread_states_record(id,space_id,opener,opener_id,holder_id,held,severity,review_id,
        outcome,resolved_by,resolved_at,outcome_details,record)
    SELECT id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,resolved_by,
        resolved_at,
        CASE WHEN cause IS NULL THEN outcome_details
            ELSE json_patch(COALESCE(outcome_details,'{}'),json_object('cause',cause)) END,
        json_patch(json_object('kind',kind,'name',name,'created_at',created_at),
            json_object('holder_name',holder_name,'holder_number',holder_number,
                'opener_name',opener_name,'opener_number',opener_number,
                'resolver_id',resolver_id))
    FROM thread_states;
DROP TABLE thread_states;
ALTER TABLE thread_states_record RENAME TO thread_states;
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
