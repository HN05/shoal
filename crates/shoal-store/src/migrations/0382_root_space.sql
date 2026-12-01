-- Space 0, the root of the space tree, which stands for the user. Every
-- machine records it under the same ID, without a repository, in the
-- built-in `root` mode, and every other space has a parent: a top-level
-- space's is space 0.
--
-- The journal records nothing of space 0's own, and a space's log says
-- nothing of its link to space 0 coming or going, which only a move up to
-- the top level changes.
INSERT INTO spaces(id,name,number,mode)
    VALUES ('00000000-0000-0000-0000-000000000000','user',0,'root');

DROP TRIGGER space_parent_set;
DROP TRIGGER space_parent_cleared;

INSERT INTO space_parents(space_id,parent_id)
    SELECT id,'00000000-0000-0000-0000-000000000000' FROM spaces
    WHERE id<>'00000000-0000-0000-0000-000000000000'
        AND id NOT IN (SELECT space_id FROM space_parents);

CREATE TRIGGER space_parent_set AFTER INSERT ON space_parents
WHEN NEW.parent_id<>'00000000-0000-0000-0000-000000000000' BEGIN
    SELECT journal_append('parent_changed', NEW.space_id,
        json_object('parent_id', NEW.parent_id));
END;

CREATE TRIGGER space_parent_cleared AFTER DELETE ON space_parents
WHEN OLD.parent_id<>'00000000-0000-0000-0000-000000000000' BEGIN
    SELECT journal_append('parent_changed', OLD.space_id, json_object('parent_id', NULL));
END;
