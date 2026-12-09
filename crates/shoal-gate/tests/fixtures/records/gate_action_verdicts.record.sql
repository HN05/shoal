-- The table came with gate migration 1.
INSERT INTO spaces(id,repository_id,number,narrowing,root_dir,disposable,record,task) VALUES ('work',NULL,1,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
INSERT INTO space_parents(space_id,parent_id) VALUES ('work','00000000-0000-0000-0000-000000000000');
INSERT INTO gate_action_verdicts(id,space_id,action,verdict,record) VALUES (1,'work','push a1','deny','{"reason":"A force push needs the user","created_at":1}');
