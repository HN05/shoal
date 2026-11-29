-- Rows as v0.21.0, the floor, wrote them: each destination also holds its kind, which
-- a column holds.
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-0','chat','chat-0',1);
INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,created_at)
    VALUES ('chat-0','{"kind":"ssh","host":"far","resume":true,"shoal":"/opt/shoal/bin/shoal"}','ticket','"subtree"','"all"','packing',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-1','chat','chat-1',2);
INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,created_at)
    VALUES ('chat-1','{"kind":"ssh","host":"user@near","resume":false}','ticket','"subtree"','"all"','packing',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-2','chat','chat-2',3);
INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,created_at)
    VALUES ('chat-2','{"kind":"machine","machine":"laptop","resume":true}','ticket','"subtree"','"all"','packing',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-3','chat','chat-3',4);
INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,created_at)
    VALUES ('chat-3','{"kind":"file","path":"/backups/space.shoal"}','ticket','"subtree"','"all"','packing',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-4','chat','chat-4',5);
INSERT INTO space_moves(space_id,destination,ticket,carrying,unsaved,phase,created_at)
    VALUES ('chat-4','{"kind":"held"}','ticket','"subtree"','"all"','packing',1);
