-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO claims(id) VALUES (7);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('fix',NULL,NULL,NULL,NULL,NULL,0,'{"name":"fix","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('plan',NULL,NULL,NULL,NULL,NULL,0,'{"name":"plan","created_at":0}',NULL);
INSERT INTO spaces(id,repository_id,number,narrowing,within_id,root_dir,disposable,record,task) VALUES ('talk',NULL,NULL,NULL,NULL,NULL,0,'{"name":"talk","created_at":0}',NULL);
INSERT INTO hub_member_operations(id,subject,kind,state,claim,record,created_at) VALUES (1,'fix','package','changed',NULL,'{"sent":"state-1","tried_at":1700000000,"unsent_since":1700000060}',1796480509);
INSERT INTO hub_member_operations(id,subject,kind,state,claim,record,created_at) VALUES (2,'plan','package','current',NULL,'{}',1796480509);
INSERT INTO hub_member_operations(id,subject,kind,state,claim,record,created_at) VALUES (3,'talk','handover','unconfirmed',7,'{"began_at":1700000000}',1796480509);
COMMIT;
