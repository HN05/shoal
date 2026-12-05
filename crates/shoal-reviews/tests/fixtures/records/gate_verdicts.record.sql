-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('work',NULL,1,NULL,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO gate_verdicts(id,space_id,action,verdict,record) VALUES (1,'work','push a1','deny','{"reason":"A force push needs the user","created_at":1}');
COMMIT;
