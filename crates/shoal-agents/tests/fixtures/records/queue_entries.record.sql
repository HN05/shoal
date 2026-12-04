-- Rows as core migration 416, which created the table, wrote them.
INSERT INTO spaces(id,record) VALUES ('work','{"name":"work","created_at":0}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-0','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-0','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"env":{},"kind":"launch","plan":{"launch":{"args":["--fast"],"env":{"TERM":"xterm"},"fork":"parent-session","here":true,"issue":"https://forge.example/team/repo/issues/7","model":{"effort":"high","model":"opus"},"now":true,"prompt":"Fix the login","replace":true,"run":"https://forge.example/team/repo/actions/runs/3"},"pr":"12"}}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-1','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-1','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"env":{},"kind":"launch","plan":{"launch":{"model":{"model":"sonnet"}}}}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-2','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-2','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"env":{},"kind":"launch","plan":{"launch":{"model":{"effort":"low"}}}}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-3','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-3','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"env":{},"kind":"launch","plan":{"launch":{}}}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-4','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-4','{"entry":{"agent":"claude","base_branch":"main","created_at":1795721037,"issue_title":"Fix the login","mode":"worker","name":"fix-login","seen_at":1795721040,"starts_at_once":true,"stop_reason":"critical memory pressure","wakes_when":"an update arrives for it"},"env":{"TERM":"xterm"},"issue_labels":["bug"],"kind":"launch","narrowing":{"any_space":"propose","merge":"direct"},"plan":{"launch":{"args":["--fast"],"env":{"TERM":"xterm"},"fork":"parent-session","here":true,"issue":"https://forge.example/team/repo/issues/7","model":{"effort":"high","model":"opus"},"now":true,"prompt":"Fix the login","replace":true,"run":"https://forge.example/team/repo/actions/runs/3"},"pr":"12"},"priority":75,"source":{"kind":"trigger","name":"nightly"}}');
INSERT INTO agent_queue(id,kind,state) VALUES ('entry-5','launch','queued');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-5','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"env":{},"kind":"launch","plan":{"launch":{"args":["--fast"],"env":{"TERM":"xterm"},"fork":"parent-session","here":true,"issue":"https://forge.example/team/repo/issues/7","model":{"effort":"high","model":"opus"},"now":true,"prompt":"Fix the login","replace":true,"run":"https://forge.example/team/repo/actions/runs/3"},"pr":"12"},"source":{"kind":"manual"}}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('entry-6','restore','queued','work','run-6');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-6','{"automatic":true,"entry":{"agent":"claude","base_branch":"main","created_at":1795721037,"issue_title":"Fix the login","mode":"worker","name":"fix-login","seen_at":1795721040,"starts_at_once":true,"stop_reason":"critical memory pressure","wakes_when":"an update arrives for it"},"env":{"TERM":"xterm"},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('entry-7','restore','queued','work','run-7');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-7','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,job,handle)
    VALUES ('entry-8','job','queued','{"default_branch":true,"job":{"id":7,"labels":["shoal"],"name":"rust","run":3},"run":{"commit":"abc","reference":"refs/pull/12/head","trigger":{"pull":{"number":12}},"url":"https://forge.example/team/repo/actions/runs/3","workflow":"ci.yml"},"space_ids":["work"]}','attempt-8');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('entry-8','{"entry":{"agent":"claude","created_at":1795721037,"name":"fix-login"},"kind":"job"}');
-- At agents migration 9, which types why an agent stopped:
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-0','restore','queued','work','cause-run-0');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-0','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"idle_sleep"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-1','restore','queued','work','cause-run-1');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-1','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"making_room"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-2','restore','queued','work','cause-run-2');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-2','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"blocked"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-3','restore','queued','work','cause-run-3');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-3','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"rate_limited"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-4','restore','queued','work','cause-run-4');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-4','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"turn_retry"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-5','restore','queued','work','cause-run-5');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-5','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"pressure","load":"memory"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-6','restore','queued','work','cause-run-6');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-6','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"pressure","load":"cpu"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-7','restore','queued','work','cause-run-7');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-7','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"disk_space","path":"/home","free_bytes":1073741824,"stop_gib":2,"resume_gib":5},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-8','restore','queued','work','cause-run-8');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-8','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"restart"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-9','restore','queued','work','cause-run-9');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-9','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"unrecorded","cause":{"kind":"pressure","load":"memory"}},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-10','restore','queued','work','cause-run-10');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-10','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"user_stop"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-11','restore','queued','work','cause-run-11');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-11','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"restore_cancelled"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-12','restore','queued','work','cause-run-12');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-12','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"moving"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-13','restore','queued','work','cause-run-13');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-13','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"taken_over"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-14','restore','queued','work','cause-run-14');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-14','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"repair"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-15','restore','queued','work','cause-run-15');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-15','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"conversion"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-16','restore','queued','work','cause-run-16');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-16','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"handoff"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-17','restore','queued','work','cause-run-17');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-17','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"removal"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-18','restore','queued','work','cause-run-18');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-18','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"shutdown"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-19','restore','queued','work','cause-run-19');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-19','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"daemon_stop"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-20','restore','queued','work','cause-run-20');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-20','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"walked_away"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-21','restore','queued','work','cause-run-21');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-21','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"machine_sleep"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-22','restore','queued','work','cause-run-22');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-22','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"machine_pause"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-23','restore','queued','work','cause-run-23');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-23','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"machine_down"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-24','restore','queued','work','cause-run-24');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-24','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"signal","signal":"SIGHUP","reached":"wrapper"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-25','restore','queued','work','cause-run-25');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-25','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"signal","signal":"SIGTERM","reached":"agent"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-26','restore','queued','work','cause-run-26');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-26','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"signal","signal":"SIGKILL","reached":"agent"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-27','restore','queued','work','cause-run-27');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-27','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"oom_kill"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-28','restore','queued','work','cause-run-28');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-28','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"refused","error":"execution run-1 is unknown"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-29','restore','queued','work','cause-run-29');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-29','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"recovery_disabled"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-30','restore','queued','work','cause-run-30');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-30','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"restore_failed","error":"the session is gone"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-31','restore','queued','work','cause-run-31');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-31','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"work_done"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-32','restore','queued','work','cause-run-32');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-32','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"restarts_elsewhere"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-33','restore','queued','work','cause-run-33');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-33','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"demo_stop"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-34','restore','queued','work','cause-run-34');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-34','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"demo_replaced","name":"web"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-35','restore','queued','work','cause-run-35');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-35','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"job_run_finished"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-36','restore','queued','work','cause-run-36');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-36','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"job_untaken"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-37','restore','queued','work','cause-run-37');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-37','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"job_rerun","cause":{"kind":"user_stop"}},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('cause-38','restore','queued','work','cause-run-38');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('cause-38','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"unknown"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
-- At agents migration 10, which adds the cause of an execution that ended without reporting:
INSERT INTO agent_queue(id,kind,state,space_id,execution_id)
    VALUES ('unreported','restore','queued','work','unreported-run');
INSERT INTO queue_entries(entry_id,record)
    VALUES ('unreported','{"automatic":true,"entry":{"agent":"claude","cause":{"kind":"unreported"},"created_at":1795721037,"name":"fix-login"},"env":{},"kind":"restore"}');
