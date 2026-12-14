-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-1','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_engagement(space_id,record) VALUES ('space-0','{"interacted_at":1795721037,"turn_ended_at":1795721000,"previous_turn_ended_at":1795720000}');
INSERT INTO space_engagement(space_id,record) VALUES ('space-1','{}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-0',1,0,'{"name":"space-0","created_at":0}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-1',2,0,'{"name":"space-1","created_at":0}');
COMMIT;
