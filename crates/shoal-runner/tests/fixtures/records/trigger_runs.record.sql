-- Rows as v0.21.0, the floor, wrote them: the run's values in columns.
INSERT INTO trigger_runs(scope,name,at,origin,outcome,queue_entry) VALUES ('global','nightly',1700000100,'source','started','entry-1');
INSERT INTO trigger_runs(scope,name,at,origin,outcome,reason) VALUES ('global','nightly',1700000200,'manual','skipped','a run of the trigger still works');
-- At core migration 365, which records the issue a run fired for:
INSERT INTO trigger_runs(scope,name,at,origin,outcome,space_id,issue) VALUES ('global','unowned',1700000000,'source','started','space-1','https://forge.example/team/repo/issues/12');
