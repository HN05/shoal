-- Rows as v0.21.0, the floor, wrote them: the record's values in columns
-- of their own.
INSERT INTO spaces(id,kind,name) VALUES ('space-0','chat','space-0');
INSERT INTO space_holds(space_id,name,reason,created_at,placed_by)
    VALUES ('space-0','a',NULL,1,'user'),('space-0','b','Keep the logs',2,'agent');
