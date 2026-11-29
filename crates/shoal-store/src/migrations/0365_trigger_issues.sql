-- An unowned_issue trigger keeps, for each issue it matches while no space
-- works on it, when the issue began to, and how long a firing holds the
-- next. A run records the issue it fired for.
CREATE TABLE trigger_issues (
    scope TEXT NOT NULL,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    unowned_since INTEGER NOT NULL,
    held_until INTEGER,
    PRIMARY KEY(scope, name, url)
);

ALTER TABLE trigger_runs ADD COLUMN issue TEXT;

DROP TRIGGER repository_triggers_removed;
CREATE TRIGGER repository_triggers_removed AFTER DELETE ON repositories BEGIN
    DELETE FROM trigger_states WHERE scope=OLD.id;
    DELETE FROM trigger_runs WHERE scope=OLD.id;
    DELETE FROM trigger_keys WHERE scope=OLD.id;
    DELETE FROM trigger_issues WHERE scope=OLD.id;
END;
