-- Rows as v0.26.1, the floor, wrote them.
INSERT INTO spaces(id,repository_id,number,narrowing,root_dir,disposable,record,task) VALUES ('work',NULL,1,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
-- At gate migration 2, which leaves the tables as they were before they moved:
INSERT INTO gate_action_verdicts(id,space_id,action,verdict,record) VALUES (1,'work','push a1','deny','{"reason":"A force push needs the user","created_at":1}');
INSERT INTO gate_action_verdicts(id,space_id,action,verdict,record) VALUES (2,'work','push a1','allow','{"reason":"A topic branch","created_at":1}');
INSERT INTO gate_action_verdicts(id,space_id,action,verdict,record) VALUES (3,'work','merge b2','escalate','{"reason":"A merge needs the user","created_at":1}');
INSERT INTO gate_action_verdicts(id,space_id,action,verdict,record) VALUES (4,'work','merge b2','failed','{"reason":"timed out","created_at":1}');
