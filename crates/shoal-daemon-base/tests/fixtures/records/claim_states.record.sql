-- Rows as core migration 418, which made claim_states from the claims
-- table, wrote them: the kind and daemon run in the record.
INSERT INTO claims(id) VALUES (1);
INSERT INTO claim_states(id,mode,record)
    VALUES (1,'shared','{"kind":"space_items","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (2);
INSERT INTO claim_states(id,mode,record)
    VALUES (2,'shared','{"kind":"space_resources","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (3);
INSERT INTO claim_states(id,mode,record)
    VALUES (3,'shared','{"kind":"announcement","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (4);
INSERT INTO claim_states(id,mode,record)
    VALUES (4,'shared','{"kind":"issue_assignees","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (5);
INSERT INTO claim_states(id,mode,record)
    VALUES (5,'shared','{"kind":"issue_dependencies","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (6);
INSERT INTO claim_states(id,mode,record)
    VALUES (6,'shared','{"kind":"blocker_sections","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (7);
INSERT INTO claim_states(id,mode,record)
    VALUES (7,'shared','{"kind":"item_body","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (8);
INSERT INTO claim_states(id,mode,record)
    VALUES (8,'shared','{"kind":"removal_record","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (9);
INSERT INTO claim_states(id,mode,record)
    VALUES (9,'shared','{"kind":"creation","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (10);
INSERT INTO claim_states(id,mode,record)
    VALUES (10,'shared','{"kind":"registry","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (11);
INSERT INTO claim_states(id,mode,record)
    VALUES (11,'shared','{"kind":"trigger_firing","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (12);
INSERT INTO claim_states(id,mode,record)
    VALUES (12,'shared','{"kind":"job_reruns","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (13);
INSERT INTO claim_states(id,mode,record)
    VALUES (13,'shared','{"kind":"job_claim","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (14);
INSERT INTO claim_states(id,mode,record)
    VALUES (14,'shared','{"kind":"pause_stop","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (15);
INSERT INTO claim_states(id,mode,record)
    VALUES (15,'shared','{"kind":"pause_change","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (16);
INSERT INTO claim_states(id,mode,record)
    VALUES (16,'shared','{"kind":"report_order","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (17);
INSERT INTO claim_states(id,mode,record)
    VALUES (17,'shared','{"kind":"place","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (18);
INSERT INTO claim_states(id,mode,record)
    VALUES (18,'shared','{"kind":"agent_admission","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (19);
INSERT INTO claim_states(id,mode,record)
    VALUES (19,'shared','{"kind":"queue_admission","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (20);
INSERT INTO claim_states(id,mode,record)
    VALUES (20,'shared','{"kind":"restart_decision","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (21);
INSERT INTO claim_states(id,mode,record)
    VALUES (21,'shared','{"kind":"restart_action","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (22);
INSERT INTO claim_states(id,mode,record)
    VALUES (22,'shared','{"kind":"membership","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (23);
INSERT INTO claim_states(id,mode,record)
    VALUES (23,'shared','{"kind":"member_name","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (24);
INSERT INTO claim_states(id,mode,record)
    VALUES (24,'shared','{"kind":"hub_delivery","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (25);
INSERT INTO claim_states(id,mode,record)
    VALUES (25,'shared','{"kind":"shared_round","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (26);
INSERT INTO claim_states(id,mode,record)
    VALUES (26,'shared','{"kind":"package_upload","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (27);
INSERT INTO claim_states(id,mode,record)
    VALUES (27,'shared','{"kind":"operation_step","daemon_run":"run"}');
INSERT INTO claims(id) VALUES (28);
INSERT INTO claim_states(id,mode,record)
    VALUES (28,'exclusive','{"kind":"saved_work","daemon_run":"run"}');
