-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('chat-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('chat-1','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO spaces(id,number,narrowing,disposable,record) VALUES ('chat-0',1,'{"merge":"gate","push":"propose"}',0,'{"name":"chat-0","created_at":0}');
INSERT INTO spaces(id,number,narrowing,disposable,record) VALUES ('chat-1',2,'{"control_any_space":"propose"}',0,'{"name":"chat-1","created_at":0}');
COMMIT;
