-- Rows as v0.21.0, the floor, wrote them: the shape they keep.
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-0','chat','chat-0',1);
INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,created_at)
    VALUES ('chat-0','{"kind":"held"}','ticket','"subtree"','{"confirmed":{"children":["child"],"detached_head":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","files":true,"files_restorable":true}}','packing',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-1','chat','chat-1',2);
INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,created_at)
    VALUES ('chat-1','{"kind":"held"}','ticket','"subtree"','{"confirmed":{"detached_head":null,"files":false,"files_restorable":false}}','packing',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-2','chat','chat-2',3);
INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,created_at)
    VALUES ('chat-2','{"kind":"held"}','ticket','"subtree"','"all"','packing',1);
