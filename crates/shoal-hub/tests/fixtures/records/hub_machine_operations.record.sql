-- Rows as migration 21, which made the table, would write them: the
-- outcome of each of a machine's move tickets.
INSERT INTO hub_members(id,kind,public_key,record) VALUES ('laptop','machine','key-laptop','{"name":"laptop","joined_at":1}');
INSERT INTO hub_machine_operations(subject,kind,state,record)
    VALUES ('laptop','move_ticket','claimed','{"space":"space-0","ticket":"ticket-0"}'),
        ('laptop','move_ticket','fenced','{"space":"space-1","ticket":"ticket-1"}');
-- A space taken over from a machine, a chat placed where its workspace
-- went, and a hand-over that a release before Shoal recorded releases
-- placed.
INSERT INTO hub_machine_operations(subject,kind,state,record)
    VALUES ('laptop','handover','claimed','{"space":"plan"}');
INSERT INTO hub_machine_operations(subject,kind,state,record)
    VALUES ('laptop','handover','released','{"space":"talk","to":"desk","within":"fix","destination":{"release":"0.22.1","message":{"to":"hub"}}}');
INSERT INTO hub_machine_operations(subject,kind,state,record)
    VALUES ('laptop','handover','kept','{"space":"fix","destination":{"message":{"to":"hub"}}}');
