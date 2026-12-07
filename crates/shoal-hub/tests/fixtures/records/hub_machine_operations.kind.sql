-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO claims(id) VALUES (7);
INSERT INTO hub_members(id,kind,public_key,number,battery,availability,record) VALUES ('laptop','machine','AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE',NULL,NULL,'auto','{"name":"laptop","joined_at":1}');
INSERT INTO hub_machine_operations(id,subject,kind,state,claim,record,created_at) VALUES (1,'laptop','move_ticket','claimed',NULL,'{"space":"space-0","ticket":"ticket-0"}',1796480509);
INSERT INTO hub_machine_operations(id,subject,kind,state,claim,record,created_at) VALUES (2,'laptop','move_ticket','fenced',NULL,'{"space":"space-1","ticket":"ticket-1"}',1796480509);
INSERT INTO hub_machine_operations(id,subject,kind,state,claim,record,created_at) VALUES (3,'laptop','handover','claimed',NULL,'{"space":"plan"}',1796480509);
INSERT INTO hub_machine_operations(id,subject,kind,state,claim,record,created_at) VALUES (4,'laptop','handover','released',7,'{"space":"talk","to":"desk","within":"fix","destination":{"release":"0.22.1","message":{"to":"hub"}}}',1796480509);
COMMIT;
