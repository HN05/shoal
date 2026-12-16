-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-1','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-0',1,0,'{"name":"Fix login","labels":["ios"],"mode":"worker","created_at":1,"agent_started":true}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-1',2,0,'{"name":"space-1","created_at":2}');
COMMIT;
