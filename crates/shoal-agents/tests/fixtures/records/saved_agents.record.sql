-- Rows of agents migration 2, which created the saved agents.
INSERT INTO spaces(id,record) VALUES ('space','{"name":"space","created_at":0}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','stopped','stopped','{"agent":"claude","stopped_at":1700000000}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','unreadable','last_session','{}');
-- At agents migration 8, which types why an agent stopped:
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-0','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"idle_sleep"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-1','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"making_room"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-2','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"blocked"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-3','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"rate_limited"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-4','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"turn_retry"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-5','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"pressure","load":"memory"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-6','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"pressure","load":"cpu"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-7','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"disk_space","path":"/home","free_bytes":1073741824,"stop_gib":2,"resume_gib":5}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-8','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"restart"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-9','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"unrecorded","cause":{"kind":"pressure","load":"memory"}}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-10','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"user_stop"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-11','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"restore_cancelled"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-12','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"moving"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-13','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"taken_over"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-14','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"repair"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-15','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"conversion"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-16','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"handoff"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-17','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"removal"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-18','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"shutdown"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-19','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"daemon_stop"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-20','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"walked_away"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-21','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"machine_sleep"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-22','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"machine_pause"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-23','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"machine_down"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-24','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"signal","signal":"SIGHUP","reached":"wrapper"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-25','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"signal","signal":"SIGTERM","reached":"agent"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-26','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"signal","signal":"SIGKILL","reached":"agent"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-27','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"oom_kill"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-28','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"refused","error":"execution run-1 is unknown"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-29','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"recovery_disabled"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-30','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"restore_failed","error":"the session is gone"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-31','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"work_done"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-32','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"restarts_elsewhere"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-33','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"demo_stop"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-34','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"demo_replaced","name":"web"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-35','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"job_run_finished"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-36','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"job_untaken"}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-37','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"job_rerun","cause":{"kind":"user_stop"}}}');
INSERT INTO saved_agents(space_id,execution_id,kind,record)
    VALUES ('space','cause-38','stopped','{"agent":"claude","stopped_at":1700000000,"cause":{"kind":"unknown"}}');
