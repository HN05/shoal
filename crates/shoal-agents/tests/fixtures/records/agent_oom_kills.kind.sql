-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO agent_oom_kills(space_id,kills,record) VALUES ('space-0',2,'{"killed_at":1795721037,"execution":"agent"}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-0',1,0,'{"name":"space-0","created_at":0}');
COMMIT;
