-- Rows as v0.21.0, the floor, wrote them: what an alert says and names in
-- columns, and its files another machine keeps in one of their own.
INSERT INTO alerts(created_at,kind,sender,space,subject,message,relayed_files)
    VALUES (1,'message','shoal','work','3.1','Report attached','[{"id":3,"machine":"laptop","name":"report.md","space":"work","title":"Findings"},{"id":4,"name":"chart.png","path":"/state/files/4","space":"work"}]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'approval_requested','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'approval_withdrawn','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'push_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'thread_posted','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'thread_forwarded','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'thread_resolved','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'resource_busy','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'port_conflict','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'agent_exited','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'agent_stopped','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'agent_resumed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'recovery_blocked','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'saved_work_unreadable','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'move_finished','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'space_moved','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'workspace_removed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'read_ended','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'workspace_done','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'space_blocked','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'cleanup_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'removal_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'stop_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'hook_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'gate_unavailable','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'message','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'approval_decided','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'review_finished','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'ready_marked','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'pr_ended','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'gate_decided','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'idle_wake','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'wake_timer','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'turn_retried','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'chat_message_unsent','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'load_warning','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'journal_bounded','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'blockers_changed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'space_absorbed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'base_changed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'branches_conflict','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'item_activity','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'queue_started','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'queue_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'start_warned','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'issue_shared','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'start_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'preparation_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'seed_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'caches_emptied','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'results_deleted','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'forge_limited','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'system_shutdown','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'daemon_stopped','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'handed_over','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'keep_awake_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'repository_removed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'trust_left','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'turn_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'state_report_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'environment_problem','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'sync_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'update_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'access_stalled','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'runner_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'jobs_rerun','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'config_ignored','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'unassign_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'release_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'lease_taken','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'hub_refused','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'space_conflict','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'space_renumbered','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'alert_renumbered','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'hub_expired','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'hub_package_refused','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'space_diverged','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'machine_unreachable','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'handover_failed','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'spaces_taken_over','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'shared_file_kept','shoal','Seen','[]');
INSERT INTO alerts(created_at,kind,sender,message,relayed_files)
    VALUES (1,'shared_repository_failed','shoal','Seen','[]');
