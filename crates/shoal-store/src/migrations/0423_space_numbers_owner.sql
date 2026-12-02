-- The spaces' writer numbers each space as it inserts it.
DROP TRIGGER space_created;
CREATE TRIGGER space_created AFTER INSERT ON spaces BEGIN
    SELECT journal_append('created', NEW.id, json_object());
    SELECT journal_append('ready', NEW.id, json_object())
        WHERE NEW.id IN (SELECT id FROM workspaces WHERE state='ready');
    SELECT journal_append('child_created', parent_id, json_object('id', NEW.id))
        FROM space_parents WHERE space_id=NEW.id;
END;
