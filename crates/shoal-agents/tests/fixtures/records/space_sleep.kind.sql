-- Rows as v0.27.4, the floor, wrote them.
BEGIN;
PRAGMA defer_foreign_keys=ON;
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-0','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_parents(space_id,parent_id,record) VALUES ('space-1','00000000-0000-0000-0000-000000000000','{}');
INSERT INTO space_sleep(space_id,sleep) VALUES ('space-0','turn');
INSERT INTO space_sleep(space_id,sleep) VALUES ('space-1','permanent');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-0',1,0,'{"name":"space-0","created_at":0}');
INSERT INTO spaces(id,number,disposable,record) VALUES ('space-1',2,0,'{"name":"space-1","created_at":0}');
COMMIT;
-- At agents migration 33
INSERT INTO log(at,class,kind,key,space,compressed,body) VALUES (1,'state','space_sleep','space-2','space-2',0,X'82A873706163655F6964A773706163652D32A5736C656570A66D616E75616C');
