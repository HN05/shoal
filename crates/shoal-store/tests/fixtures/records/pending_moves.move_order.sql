-- Rows as v0.21.0, the floor, wrote them: the shape they keep.
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-0','chat','chat-0',1);
INSERT INTO pending_moves(space_id,move_order,created_at)
    VALUES ('chat-0','{"check_only":true,"checkpoint":3,"consent":"any","destination":{"kind":"machine","machine":"laptop","resume":true},"keep":true,"recursive":true,"spaces":["work"]}',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-1','chat','chat-1',2);
INSERT INTO pending_moves(space_id,move_order,created_at)
    VALUES ('chat-1','{"consent":{"answered":"End work and chat?"},"destination":{"host":"far","kind":"ssh","resume":false,"shoal":"/opt/shoal"},"recursive":false,"spaces":["work","chat"]}',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-2','chat','chat-2',3);
INSERT INTO pending_moves(space_id,move_order,created_at)
    VALUES ('chat-2','{"destination":{"host":"near","kind":"ssh","resume":true},"recursive":false,"spaces":[]}',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-3','chat','chat-3',4);
INSERT INTO pending_moves(space_id,move_order,created_at)
    VALUES ('chat-3','{"destination":{"kind":"file","path":"/backups/work.shoal"},"recursive":true,"spaces":["work"]}',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-4','chat','chat-4',5);
INSERT INTO pending_moves(space_id,move_order,created_at)
    VALUES ('chat-4','{"destination":{"kind":"directory","path":"/backups"},"recursive":true,"spaces":["work"]}',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-5','chat','chat-5',6);
INSERT INTO pending_moves(space_id,move_order,created_at)
    VALUES ('chat-5','{"destination":{"kind":"client","path":"/tmp/work.shoal"},"recursive":true,"spaces":["work"]}',1);
INSERT INTO spaces(id,kind,name,number)
    VALUES ('chat-6','chat','chat-6',7);
INSERT INTO pending_moves(space_id,move_order,created_at)
    VALUES ('chat-6','{"destination":{"kind":"held"},"recursive":true,"spaces":["work"]}',1);
