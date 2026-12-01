-- The user takes part in threads as space 0, which stands for them: a
-- thread the user holds names space 0 as its holder, and a thread the user
-- opened or resolved, a post the user sent and a forward to the user name
-- it too. Only Shoal, which is no party, leaves these columns empty. The
-- holder is never empty, which takes a rebuild; its indexes and triggers
-- come back after it.
UPDATE thread_posts SET sender_id='00000000-0000-0000-0000-000000000000'
    WHERE sender='user' AND sender_id IS NULL;
UPDATE thread_posts SET forwarded_to='00000000-0000-0000-0000-000000000000'
    WHERE forwards AND forwarded_to IS NULL;

PRAGMA legacy_alter_table=ON;

CREATE TABLE threads_parties (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    space_number INTEGER,
    number INTEGER NOT NULL,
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
INSERT INTO threads_parties(id,space_id,space_number,number,kind,name,created_at,opener,holder_id,
        outcome,resolved_by,resolver_id,resolved_at,severity,review_id,holder_name,holder_number,
        held,opener_id,opener_name,opener_number,cause,outcome_details)
    SELECT id,space_id,space_number,number,kind,name,created_at,opener,
            COALESCE(holder_id,'00000000-0000-0000-0000-000000000000'),outcome,resolved_by,
            iif(resolved_by='user',
                COALESCE(resolver_id,'00000000-0000-0000-0000-000000000000'),resolver_id),
            resolved_at,severity,review_id,holder_name,holder_number,held,
            iif(opener='user',COALESCE(opener_id,'00000000-0000-0000-0000-000000000000'),
                opener_id),
            opener_name,opener_number,cause,outcome_details
        FROM threads;
DELETE FROM sqlite_sequence WHERE name='threads_parties';
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'threads_parties', seq FROM sqlite_sequence WHERE name='threads';
DROP TABLE threads;
ALTER TABLE threads_parties RENAME TO threads;
CREATE UNIQUE INDEX threads_number ON threads(space_number, number);
CREATE INDEX threads_space ON threads(space_id, id);
CREATE INDEX threads_holder ON threads(holder_id);
CREATE INDEX threads_review ON threads(review_id) WHERE review_id IS NOT NULL;
CREATE INDEX threads_opener ON threads(opener_id) WHERE opener_id IS NOT NULL;
CREATE TRIGGER space_changes_resolved AFTER UPDATE OF outcome ON threads
WHEN NEW.outcome IS NOT NULL BEGIN
    DELETE FROM space_current_thread WHERE thread_id=NEW.id;
END;
CREATE TRIGGER space_changes_parties_changed AFTER UPDATE OF holder_id,space_id ON threads
BEGIN
    DELETE FROM space_current_thread WHERE thread_id=NEW.id
        AND space_id IS NOT NEW.holder_id AND space_id IS NOT NEW.space_id;
END;
CREATE TRIGGER thread_opened AFTER INSERT ON threads WHEN NOT NEW.held BEGIN
    SELECT journal_append('thread_opened', NEW.space_id,
        json_object('space_number', NEW.space_number, 'number', NEW.number, 'name', NEW.name));
END;
CREATE TRIGGER thread_released AFTER UPDATE OF held ON threads
WHEN OLD.held AND NOT NEW.held BEGIN
    SELECT journal_append('thread_opened', NEW.space_id,
        json_object('space_number', NEW.space_number, 'number', NEW.number, 'name', NEW.name));
    SELECT journal_append('thread_posted', NEW.space_id,
        json_object('thread_id', thread_id, 'text', text, 'sender', sender,
            'sender_name', sender_name, 'forwarded_to', forwarded_to,
            'forwarded_name', forwarded_name))
        FROM thread_posts WHERE thread_id=NEW.id AND NOT forwards ORDER BY id;
END;
CREATE TRIGGER thread_resolved AFTER UPDATE OF outcome,cause,outcome_details ON threads
WHEN (OLD.outcome IS NOT NEW.outcome OR OLD.cause IS NOT NEW.cause
        OR OLD.outcome_details IS NOT NEW.outcome_details)
    AND NOT NEW.held BEGIN
    SELECT journal_append('thread_resolved', NEW.space_id,
        json_object('space_number', NEW.space_number, 'number', NEW.number, 'name', NEW.name,
            'outcome', NEW.outcome));
END;

PRAGMA legacy_alter_table=OFF;
