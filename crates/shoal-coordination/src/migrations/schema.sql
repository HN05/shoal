-- The schema the migrations of the coordination schema make, which a new database
-- takes. Written by
-- SHOAL_WRITE_SCHEMA=1 cargo nextest run -p shoal-coordination -E 'test(a_new_database_takes)'

CREATE TABLE thread_holders (
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,
    PRIMARY KEY(thread_id, space_id)
);

CREATE TABLE thread_links (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    PRIMARY KEY(space_id, thread_id)
);

CREATE TABLE space_current_thread (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE
);

CREATE TABLE thread_post_changes (
    post_id INTEGER NOT NULL REFERENCES thread_posts(id) ON DELETE CASCADE,
    change_id INTEGER NOT NULL REFERENCES space_changes(id) ON DELETE CASCADE,
    PRIMARY KEY(post_id, change_id)
);

CREATE TABLE thread_post_files (
    post_id INTEGER NOT NULL REFERENCES thread_posts(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    file_id INTEGER NOT NULL,
    PRIMARY KEY(post_id, position)
);

CREATE TABLE "space_scopes" (
    token TEXT PRIMARY KEY,
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "space_change_numbers" (
    space_id TEXT PRIMARY KEY,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "space_change_bases" (
    space_id TEXT PRIMARY KEY REFERENCES spaces(id) ON DELETE CASCADE,
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE TABLE "space_change_commands" (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    call TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, call)
);

CREATE TABLE "space_edit_reports" (
    space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    PRIMARY KEY(space_id, path)
);

CREATE TABLE "space_changes" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    space_id TEXT NOT NULL,
    number INTEGER NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    author TEXT NOT NULL CHECK(author IN ('agent','mixed','others')),
    kind TEXT NOT NULL CHECK(kind IN ('text','generated','binary','large')),
    thread_id INTEGER REFERENCES threads(id) ON DELETE CASCADE,
    start INTEGER,
    end INTEGER,
    latest_start INTEGER,
    latest_end INTEGER,
    state TEXT NOT NULL CHECK(state IN ('unchanged','changed','outdated')),
    removed TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(removed)),
    added TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(added)),
    record TEXT NOT NULL CHECK (json_valid(record)),
    UNIQUE(space_id, number),
    CHECK((start IS NULL) = (end IS NULL)
        AND (latest_start IS NULL) = (latest_end IS NULL)
        AND (start IS NULL) = (latest_start IS NULL))
);

CREATE TABLE "thread_code" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    post_id INTEGER NOT NULL REFERENCES thread_posts(id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    start INTEGER,
    end INTEGER,
    latest_start INTEGER,
    latest_end INTEGER,
    state TEXT NOT NULL CHECK(state IN ('unchanged','changed','outdated')),
    record TEXT NOT NULL CHECK (json_valid(record)),
    CHECK((start IS NULL) = (end IS NULL)
        AND (latest_start IS NULL) = (latest_end IS NULL)
        AND (start IS NULL) = (latest_start IS NULL))
);

CREATE TABLE "thread_states" (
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

CREATE TABLE "thread_posts" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    thread_id INTEGER NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    side TEXT CHECK(side IN ('opener','holder')),
    sender TEXT NOT NULL CHECK(sender IN ('user','space','shoal')),
    sender_id TEXT,
    in_chat INTEGER NOT NULL DEFAULT 0 CHECK(in_chat IN (0,1)),
    forwards INTEGER NOT NULL DEFAULT 0 CHECK(forwards IN (0,1)),
    alert_id INTEGER,
    ui TEXT CHECK (json_valid(ui)),
    answer TEXT CHECK (json_valid(answer)),
    record TEXT NOT NULL CHECK (json_valid(record))
);

CREATE INDEX space_current_thread_thread ON space_current_thread(thread_id);

CREATE INDEX thread_post_changes_change ON thread_post_changes(change_id);

CREATE INDEX thread_post_files_file ON thread_post_files(file_id);

CREATE INDEX space_scopes_space ON space_scopes(space_id);

CREATE INDEX space_changes_thread ON space_changes(thread_id);

CREATE INDEX space_changes_repository ON space_changes(repository_id);

CREATE INDEX thread_code_post ON thread_code(post_id);

CREATE INDEX thread_code_space ON thread_code(space_id);

CREATE INDEX thread_code_repository ON thread_code(repository_id);

CREATE INDEX thread_states_space ON thread_states(space_id, id);

CREATE INDEX thread_states_holder ON thread_states(holder_id);

CREATE INDEX thread_states_review ON thread_states(review_id) WHERE review_id IS NOT NULL;

CREATE INDEX thread_states_opener ON thread_states(opener_id) WHERE opener_id IS NOT NULL;

CREATE INDEX thread_posts_thread ON thread_posts(thread_id, id);

CREATE INDEX thread_posts_sender ON thread_posts(sender_id) WHERE sender_id IS NOT NULL;

CREATE INDEX thread_posts_alert ON thread_posts(alert_id) WHERE alert_id IS NOT NULL;

CREATE TRIGGER space_changes_resolved AFTER UPDATE OF outcome ON thread_states
WHEN NEW.outcome IS NOT NULL BEGIN
    DELETE FROM space_current_thread WHERE thread_id=NEW.id;
END;

CREATE TRIGGER space_changes_parties_changed AFTER UPDATE OF holder_id,space_id ON thread_states
BEGIN
    DELETE FROM space_current_thread WHERE thread_id=NEW.id
        AND space_id IS NOT NEW.holder_id AND space_id IS NOT NEW.space_id;
END;
