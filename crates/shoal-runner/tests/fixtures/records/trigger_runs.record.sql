-- Rows as v0.26.1, the floor, wrote them.
BEGIN;
INSERT INTO trigger_runs(id,scope,name,origin,outcome,launch,record) VALUES (1,'global','nightly','source','started',NULL,'{"at":1700000100,"reason":null,"space_id":null,"queue_entry":"entry-1","issue":null}');
INSERT INTO trigger_runs(id,scope,name,origin,outcome,launch,record) VALUES (2,'global','nightly','manual','skipped',NULL,'{"at":1700000200,"reason":"a run of the trigger still works","space_id":null,"queue_entry":null,"issue":null}');
INSERT INTO trigger_runs(id,scope,name,origin,outcome,launch,record) VALUES (3,'global','unowned','source','started',NULL,'{"at":1700000000,"reason":null,"space_id":"space-1","queue_entry":null,"issue":"https://forge.example/team/repo/issues/12"}');
COMMIT;
