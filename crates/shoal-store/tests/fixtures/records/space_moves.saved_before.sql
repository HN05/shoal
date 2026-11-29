-- Rows as v0.21.0, the floor, wrote them: the shape they keep.
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-0','chat','chat-0',1);
INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,created_at,saved_before)
    VALUES ('chat-0','{"kind":"held"}','ticket','"subtree"','"all"','packing',1,'{"work":["run-1"]}');
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-1','chat','chat-1',2);
INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,created_at,saved_before)
    VALUES ('chat-1','{"kind":"held"}','ticket','"subtree"','"all"','packing',1,'{}');
