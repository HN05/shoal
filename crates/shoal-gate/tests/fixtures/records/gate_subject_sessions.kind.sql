-- Rows as v0.26.1, the floor, wrote them.
INSERT INTO spaces(id,repository_id,number,narrowing,root_dir,disposable,record,task) VALUES ('work',NULL,1,NULL,NULL,0,'{"name":"work","created_at":0}',NULL);
-- At gate migration 2, which leaves the tables as they were before they moved:
INSERT INTO gate_subject_sessions(space_id,subject,record) VALUES ('work','subject-0','{"agent":"claude","rules":{"instructions":["Allow pushes to topic branches"],"escalate":["A force push"]},"session":"session-0","seen":"a1","updated_at":1}');
INSERT INTO gate_subject_sessions(space_id,subject,record) VALUES ('work','subject-1','{"agent":"claude","rules":{"instructions":[],"escalate":[]},"session":"session-1","seen":null,"updated_at":1}');
