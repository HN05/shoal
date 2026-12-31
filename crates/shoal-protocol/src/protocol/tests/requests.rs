use std::collections::BTreeSet;

use serde::Deserialize;
use serde::de::{self, Deserializer, Visitor};

use super::*;

const REQUESTS: &[&str] = &[
    r#""status""#,
    r#""reload_config""#,
    r#"{"slow_units":{"since":1795900000,"machine":"desk"}}"#,
    r#"{"change_log":{"after":81234,"space":"3","class":"journal","limit":500}}"#,
    r#""change_log_records""#,
    r#"{"copy_store":{"destination":"/tmp/snapshot.db"}}"#,
    r#""list_repositories""#,
    r#""repositories_elsewhere""#,
    r#""repository_listing""#,
    r#"{"worktree_repository":{"path":"/work/fix"}}"#,
    r#"{"register_repository":{"source":"app","name":null,"path":null,"shared":true}}"#,
    r#"{"register_contribution":{"source":"https://forge.example/team/app","name":"app","agent":"codex","search_path":"/usr/bin:/bin"}}"#,
    r#"{"hold_contribution":{"repository":"r1"}}"#,
    r#"{"receive_commits":{"origin":"https://forge.example/team/app","commit":"0123456789abcdef0123456789abcdef01234567","branch":"main"}}"#,
    r#"{"rename_repository":{"repository":{"value":".","path":"/work/app"},"name":"web"}}"#,
    r#"{"share_repository":{"repository":"app","shared":true}}"#,
    r#"{"local_config_path":{"repository":"app"}}"#,
    r#"{"edit_local_config":{"repository":"app","shared":false,"changes":[{"key":"setup.command","value":null}]}}"#,
    r#"{"remove_repository":{"repository":"r1","machine":"desk"}}"#,
    r#"{"preview_repository_removal":{"repository":"r1","machine":"desk"}}"#,
    r#"{"plan_repository_moves":{"root":"/work","regular_dir":false}}"#,
    r#"{"move_repositories":{"regular_dir":true}}"#,
    r#"{"sync_repository":{"repository":"app"}}"#,
    r#""failing_syncs""#,
    r#"{"list_branches":{"repository":"app"}}"#,
    r#"{"kept_branches":{"repository":"app"}}"#,
    r#"{"delete_kept_branches":{"branches":[{"repository_id":"r1","branch":"fix","head":"abc"}]}}"#,
    r#"{"keep_repository_agent_environment":{"repository":"app","environment":{"CODEX_HOME":"/codex"}}}"#,
    r#"{"open_branch":{"path":null,"repository":"app","branch":"fix","git_profile":null,"base":"main","parent":null}}"#,
    r#"{"create_workspace":{"path":"/work/fix","repository":"app","name":"fix","base":null,"git_profile":"work","parent":"c1"}}"#,
    r#"{"reopen_workspace":{"workspace":"fix"}}"#,
    r#"{"launch_permissions":{"workspace":"fix","mode":"review","narrowing":{"push":"propose"}}}"#,
    r#"{"held_permissions":{"repository":"r1"}}"#,
    r#"{"open_pull_head":{"repository":"app","url":"https://forge.example/team/app/pulls/8","head":{"number":8,"reference":"refs/pull/8/head","commit":"abc"},"parent":null}}"#,
    r#"{"create_child":{"parent":"fix","name":"part","base":null}}"#,
    r#"{"add_worktree":{"space":"app-chat","start":{"at":"v1.4.0"},"path":"/work/v1","git_profile":"work","issue":"https://forge.example/team/app/issues/42","claim":"shared"}}"#,
    r#"{"rename_branch":{"workspace":"fix","branch":"fix-2"}}"#,
    r#"{"create_branch":{"workspace":"pr-8","branch":{"named":"fix-8"}}}"#,
    r#""untracked_worktrees""#,
    r#"{"list_spaces":{"question":"read"}}"#,
    r#"{"judge_spaces":{"acting":{"inspect_workspace":{"workspace":"0"}}}}"#,
    r#"{"list_spaces_everywhere":{"here":true,"question":"control"}}"#,
    r#"{"find_spaces":{"target":{"item":{"kind":"pr","input":"7"}}}}"#,
    r#"{"locate_space":{"space":"3"}}"#,
    r#"{"resolve":{"selector":"r12/pr42","space":"3"}}"#,
    r#"{"containing_worktree":{"directory":"/work/fix","selected":"3"}}"#,
    r#"{"find_worktree":{"directory":"/work/fix/src"}}"#,
    r#"{"worktree_setup":{"worktree":{"number":12}}}"#,
    r#"{"check_worktree_access":{"worktree":{"number":12},"access":"write"}}"#,
    r#"{"resolve_current":{"current":"..","directory":"/work/fix"}}"#,
    r#"{"resolve_set":{"selectors":["m1/s:-done","r12/pr42/s"],"space":"3","page":{"limit":20,"after":"s6"}}}"#,
    r#"{"status_lines":{"selectors":["s3","m1/s:working"],"space":"3","page":{"limit":20,"after":"s6"}}}"#,
    r#"{"selector_candidates":{"kinds":["issue","thread"],"owner":"r12","space":"3","repository":"app"}}"#,
    r#"{"select_spaces":{"spaces":["3"],"machines":[{"named":"laptop"}],"below":true}}"#,
    r#"{"set_space":{"space":"3","change":{"name":"Login retries","priority":75}}}"#,
    r#"{"reparent_space":{"space":"7","parent":"0"}}"#,
    r#"{"set_worktree_access":{"space":"3","worktree":{"number":7},"access":"read","hold":{"reason":"reviews it"}}}"#,
    r#"{"release_worktree":{"space":"3","worktree":{"number":7}}}"#,
    r#"{"send_replica":{"asked":{"of_space":"3"},"to":"laptop","held":["0b8c2f52-3a1e-4f61-9d2a-6f1e2b3c4d5e"]}}"#,
    r#"{"sync_worktree":{"worktree":"5f0c1d2e","from":"laptop","round":7}}"#,
    r#"{"take_sync_answer":{"worktree":"5f0c1d2e","round":7}}"#,
    r#"{"worktree_changed":{"worktree":"5f0c1d2e"}}"#,
    r#"{"await_synced":{"worktree":"5f0c1d2e","seq":4}}"#,
    r#""list_worktrees""#,
    r#"{"enter_worktree":{"worktree":{"number":7}}}"#,
    r#"{"change_directory":{"to":{"worktree":{"number":7}}}}"#,
    r#"{"space_places":{"space":"fix"}}"#,
    r#"{"check_base_workspace":{"workspace":"part","base":"fix"}}"#,
    r#"{"set_base_workspace":{"workspace":"part","base":"fix"}}"#,
    r#"{"inspect_workspace":{"workspace":"fix"}}"#,
    r#"{"copy_origin":{"source":{"workspace":"fix","checkpoint":2}}}"#,
    r#"{"enter_space":{"space":"fix"}}"#,
    r#"{"verify_workspace":{"workspace":"fix","on_branch":true}}"#,
    r#"{"fast_forward_workspace":{"workspace":"fix","branch":"main"}}"#,
    r#"{"revert_merge":{"workspace":"fix","merged":{"merge_commit":"abc","head":"def","commits":["def"],"head_ref":null},"message":"Revert","start":"0123456789abcdef0123456789abcdef01234567"}}"#,
    r#"{"refresh_workspace":{"workspace":"fix"}}"#,
    r#"{"issue_scope":{"space":"fix"}}"#,
    r#"{"revoke_scope":{"space":"fix","token":"t1"}}"#,
    r#"{"space_environment":{"space":"fix"}}"#,
    r#"{"space_status":{"space":"fix"}}"#,
    r#"{"tracked_config":{"space":"7"}}"#,
    r#"{"space_sessions":{"space":"fix"}}"#,
    r#"{"follow_session":{"space":"fix","session":"abc","from":{"p/abc.jsonl":{"offset":12,"size":20}},"tail":65536,"again":true}}"#,
    r#"{"read_session_file":{"space":"fix","session":"abc","file":"p/abc.jsonl","offset":12,"length":4096}}"#,
    r#"{"follow_session_events":{"space":"fix","session":"abc","from":{"p/abc.jsonl":{"identity":{"device":2049,"inode":81,"created":1796600000000000000,"head":7},"to":12}},"again":true}}"#,
    r#"{"read_session_page":{"space":"fix","session":"abc","file":"p/abc.jsonl","identity":{"device":2049,"inode":81,"head":7},"page":3}}"#,
    r#"{"read_session_body":{"space":"fix","session":"abc","file":"p/abc.jsonl","identity":{"device":2049,"inode":81,"head":7},"range":{"start":12,"end":9000}}}"#,
    r#"{"attach_session":{"space":"fix","viewer":{"session":"shoal-7","again":{"host":"zmx","place":"shoal-7","owned":true},"size":{"rows":40,"columns":120},"term":"xterm-256color","apps":[{"host":"rex","label":"desk"}]}}}"#,
    r#"{"copy_space":{"space":"fix","checkpoint":3,"file":"/work/fix.shoal","carrying":"subtree"}}"#,
    r#"{"diff_base":{"workspace":"fix"}}"#,
    r#"{"conflicts":{"workspace":"fix","target":null}}"#,
    r#"{"diff":{"workspace":"fix","display":{"color":true,"columns":120}}}"#,
    r#"{"pull_diff":{"space":{"space":"fix"},"item":"12"}}"#,
    r#"{"preview_merge":{"workspace":"fix","push":true,"method":"squash","message":"Fix"}}"#,
    r#"{"create_pending_worktree":{"workspace":"fix"}}"#,
    r#"{"workspace_hook":{"workspace":"fix","kind":"post_setup"}}"#,
    r#"{"layered_config":{"target":{"space":"fix"}}}"#,
    r#"{"config_value":{"space":"fix","key":{"secret":{"name":"TOKEN","source":{"value":{"cmd":["op","read"]},"tools":["gh"]}}}}}"#,
    r#"{"agent_abilities":{"space":"fix","agent":"codex"}}"#,
    r#"{"named_command":{"target":{"space":"fix"},"name":"test"}}"#,
    r#"{"commands":{"target":"global"}}"#,
    r#"{"report":{"target":{"space":"fix"}}}"#,
    r#"{"config_files":{"target":{"repository":"app"}}}"#,
    r#"{"demos":{"space":"fix"}}"#,
    r#"{"installed_agents":{"target":{"repository":"app"},"search_path":"/usr/bin:/bin"}}"#,
    r#"{"keep_agent_environment":{"workspace":"fix","environment":{}}}"#,
    r#"{"close_owned_place":{"workspace":"fix","place":{"host":"rex","place":"block:1"}}}"#,
    r#"{"place_ownership":{"space":"fix","place":{"host":"herdr","place":"w1:p1"}}}"#,
    r#"{"record_owned_place":{"workspace":"fix","origin":{"host":"rex","place":"block:1","owned":true}}}"#,
    r#""owned_places""#,
    r#"{"watch_place":{"workspace":"fix","watch":{"host":"rex","server":"","place":"block:1","instance":null,"kept_at":"abc","env":{"REX_BLOCK":"block:1"},"watcher":{"pid":42,"birth":"7"}}}}"#,
    r#"{"unwatch_place":{"workspace":"fix","host":"rex","server":"","place":"block:1","watcher":{"pid":42,"birth":"7"}}}"#,
    r#"{"edit_labels":{"target":{"repository":12},"change":{"add":["ios"],"remove":["mobile"]},"space":null,"directory":"/repo"}}"#,
    r#"{"await_commit":{"after":41}}"#,
    r#"{"view_labels":{"query":{"target":"r:ios/s"},"space":"3","directory":null}}"#,
    r#"{"view_rows":{"paths":["m[memory/free<2GiB]/name","s:blocked/progress"],"space":"3","layout":"fitting","page":{"limit":20,"after":"m2"}}}"#,
    r#"{"view_overview":{"selector":"s12","space":"3"}}"#,
    r#"{"view_section":{"selector":"s12","section":"diff","entry":"src/a.rs","space":"3","limit":50,"after":"src/a.rs"}}"#,
    r#"{"read_space_sections":{"space":"6f1c2c51-0d1e-4c42-9c55-6a4f3c1e2b10"}}"#,
    r#"{"read_space_section":{"space":"6f1c2c51-0d1e-4c42-9c55-6a4f3c1e2b10","section":"progress","limit":20,"after":"40"}}"#,
    r#"{"watch_space_events":{"since":4,"follow":true}}"#,
    r#"{"space_log":{"space":"fix","filter":"entries","limit":50}}"#,
    r#""stop_targets""#,
    r#"{"stop_space":{"space":"fix","acknowledge_unproven":false,"launches":"cancel","processes":{"stop":{"requester":42}}}}"#,
    r#"{"check_stop":{"space":"fix"}}"#,
    r#"{"stop_processes":{"space":"fix","selection":"leftovers","requester":42}}"#,
    r#"{"check_removal":{"space":"fix","include_changes":true}}"#,
    r#"{"remove_space":{"space":"fix","unsaved":"all"}}"#,
    r#"{"start_removal":{"space":"fix","unsaved":"all"}}"#,
    r#"{"remove_worktree":{"worktree":{"number":12}}}"#,
    r#"{"restore_worktree":{"worktree":{"number":12}}}"#,
    r#"{"absorb_space":{"space":"fix","into":"parent","force":true}}"#,
    r#"{"cleanup":{"dry_run":true,"spaces":"all","caches":"none","outputs":"all"}}"#,
    r#""removed_spaces""#,
    r#"{"removed_space":{"space":"fix","parent":"0"}}"#,
    r#"{"locate_removed_space":{"space":"fix"}}"#,
    r#"{"restore_space":{"space":"fix","parent":"0"}}"#,
    r#"{"drop_restored_sessions":{"space":"fix"}}"#,
    r#"{"export_removed_space":{"space":"fix","file":"/work/fix.shoal","carrying":"subtree"}}"#,
    r#"{"export_moving_space":{"space":"fix","unsaved":"all","destination":{"kind":"ssh","host":"mini","resume":true},"carrying":{"selected":["split"]},"ticket":"t1","worker":"op-1"}}"#,
    r#"{"end_moved_space":{"space":"fix","ticket":"t1","worker":"op-1"}}"#,
    r#"{"abandon_move":{"space":"fix","reason":"the import failed","ticket":"t1","worker":"op-1"}}"#,
    r#"{"deliver_move":{"space":"fix","ticket":"t1","worker":"op-1"}}"#,
    r#"{"deliver_copy":{"space":"fix","destination":{"machine":"desk","resume":true}}}"#,
    r#"{"settle_move":{"space":"fix","ticket":"t1","worker":"op-1"}}"#,
    r#"{"taken_records":{"space":"fix","carrying":"subtree"}}"#,
    r#"{"deliver_removed_space":{"space":"fix","destination":{"machine":"desk","resume":true},"carrying":"subtree","ticket":"t1"}}"#,
    r#"{"settle_removed_move":{"space":"fix","carried":["split"],"machine":"desk","ticket":"t1"}}"#,
    r#"{"read_held_package":{"space":"fix","of":{"move":"ticket"}}}"#,
    r#"{"release_held_move":{"space":"fix","ticket":"ticket"}}"#,
    r#"{"receive_move":{"ticket":"t1","resume":false,"from":"laptop","removed":true}}"#,
    r#"{"import_package":{"package":{"file":"/work/fix.shoal"},"parent":"3","repository":"app","sessions":true,"claim":{"move":"t1"}}}"#,
    r#"{"checkpoint":{"workspace":"fix","name":"before rebase"}}"#,
    r#"{"checkpoints":{"workspace":"fix","after":null}}"#,
    r#"{"saved":{"space":"fix"}}"#,
    r#"{"claim_saved":{"space":"fix","execution":"e1","claimant":{"pid":123,"birth":"Sat Nov 28 10:00:00 2026"}}}"#,
    r#"{"release_saved":{"space":"fix","executions":["e1"]}}"#,
    r#"{"take_commands":{"space":"fix","executions":["e1"]}}"#,
    r#""saved_summaries""#,
    r#"{"restore_checkpoint":{"workspace":"fix","checkpoint":2}}"#,
    r#"{"mark_done":{"space":"fix","cleanup":true,"summary":"No leak"}}"#,
    r#"{"undo_done":{"space":"fix"}}"#,
    r#"{"discard_stopped_agent":{"space":"part","execution":null}}"#,
    r#"{"change_stopped_permissions":{"agents":[{"workspace":"part","execution":"e1"}],"change":{"set":{"push":"propose"},"dropped":["merge"]}}}"#,
    r#"{"mark_ready":{"space":"fix","selection":{"kind":"pr","input":null}}}"#,
    r#"{"clear_ready":{"space":"fix","selection":{"kind":null,"input":null},"draft":true}}"#,
    r#"{"set_agent_state":{"workspace":"fix","state":"idle","session":"s1","turn_end":{"prompt_cache_secs":3600,"final_message":"Which one?"}}}"#,
    r#"{"set_progress":{"space":"fix","change":{"step_created":{"name":"Fix","state":"pending","key":"2"}}}}"#,
    r#"{"progress":{"space":"fix"}}"#,
    r#"{"sleep":{"space":"fix","sleep":"manual","interrupt":true}}"#,
    r#"{"start_woken_turn":{"workspace":"fix"}}"#,
    r#"{"report_turn_failure":{"workspace":"fix","failure":"rate_limited","turn_end":{"prompt_cache_secs":300}}}"#,
    r#"{"report_subagent":{"space":"fix","change":{"started":{"agent_id":"a1"}}}}"#,
    r#"{"report_subagent_request":{"space":"fix","execution":"e1"}}"#,
    r#"{"report_wake_end":{"space":"fix","ended":{"signalled":{"signal":"SIGTERM"}}}}"#,
    r#"{"report_proxy_retry":{"workspace":"fix","execution":"e1","retry":{"failure":"overloaded","attempt":2,"next_at":1700000000}}}"#,
    r#"{"report_upstream_reset":{"workspace":"fix","execution":"e1","resets_at":1700000000}}"#,
    r#"{"report_input":{"workspace":"fix","execution":"e1","at":1700000000}}"#,
    r#"{"report_typing":{"workspace":"fix","execution":"e1"}}"#,
    r#"{"report_attach":{"space":"fix"}}"#,
    r#"{"report_upstream_limit":{"workspace":"fix","execution":"e1","limit":{"limit":"exhausted","until":1700000000,"key":{"account":{"upstream":"https://gateway","account":"a1"},"model":"glm-5.3"},"api":"openai_responses"}}}"#,
    r#"{"report_upstream_answered":{"workspace":"fix","execution":"e1","key":{"model":"opus"}}}"#,
    r#"{"report_job_containers":{"space":"fix","created":{"containers":["job-7"],"volumes":["job-7-env"],"networks":["job-7-network"]}}}"#,
    r#"{"await_agent_wake":{"workspace":"fix","due":true,"hooked":"e1"}}"#,
    r#""list_agents""#,
    r#"{"space_agents":{"space":"fix"}}"#,
    r#"{"check_interrupt":{"space":"fix"}}"#,
    r#"{"interrupt_turns":{"space":"fix"}}"#,
    r#"{"restart_agent":{"space":"3","restart":{"wait":true,"change":{"set":{"push":"direct"}}}}}"#,
    r#"{"cancel_restart":{"space":"3"}}"#,
    r#"{"resume_agent":{"space":"3","resume":{"executions":["e1","e2"],"now":true,"alone":true,"change":{"set":{"push":"direct"}},"env":{"SHOAL_OUTPUT":"json"}}}}"#,
    r#"{"execute":{"space":"fix","wrapper":{"pid":2,"birth":"b"},"kind":"command","agent":null,"recover":false,"reattach":false,"queue_entry":null}}"#,
    r#"{"reattach":{"execution":"e1","wrapper":{"pid":2,"birth":"b"},"child":null,"group_id":2,"scope_token":"t1","agent":null,"recover":false,"running_ms":0}}"#,
    r#""check_merge""#,
    r#"{"session_signalled":{"signal":"terminate"}}"#,
    r#"{"launch":{"launch":{"target":"app","in":{"space":"3"},"mode":"chat","agent":"claude","task":["Read the build"]}}}"#,
    r#"{"settle":{"launch":{"target":"app","issue":"pick"},"dialogue":{"answers":"picks","source":"new_branch","terminal":{"focus":true,"attended":true,"shows":true,"hosts":["tmux"],"attaching":["zmx"]}}}}"#,
    r#"{"launch_modes":{"launch":{"target":"app","machine":"laptop"}}}"#,
    r#"{"receive_session":{"origin":"https://forge.example/team/app","files":[{"agent":"claude","session":"s1","path":"p/s1.jsonl","size":12}]}}"#,
    r#""chat_root""#,
    r#"{"queue_agent":{"workspace":"fix","launch":{"agent":null,"prompt":"Fix the build"}}}"#,
    r#"{"select_machine":{"named":"m2"}}"#,
    r#""list_queue""#,
    r#"{"list_machine_queue":{"other":"desk"}}"#,
    r#""list_queue_everywhere""#,
    r#"{"queued_plan":{"entry":"q1"}}"#,
    r#"{"queue_target":{"selector":"s12"}}"#,
    r#"{"open_start":{"entry":"q1"}}"#,
    r#"{"queue_remove":{"entry":"q1","machine":"fedora"}}"#,
    r#"{"queue_start":{"entry":"q1"}}"#,
    r#"{"started_launch":{"entry":"q1"}}"#,
    r#"{"queue_hold":{"entry":"q1"}}"#,
    r#"{"restore_here":{"execution":"e1","place":{"host":"rex","place":"block:1"}}}"#,
    r#"{"await_place":{"entry":"q1"}}"#,
    r#"{"queue_claim":{"entry":"q1"}}"#,
    r#"{"queue_attach":{"entry":"q1","space":"fix"}}"#,
    r#"{"queue_fail":{"entry":"q1","error":"no agent"}}"#,
    r#"{"queue_retry":{"entry":"q1","start":"here"}}"#,
    r#"{"cancel_pooled":{"space":"fix"}}"#,
    r#"{"blocker_done":{"space":"fix"}}"#,
    r#"{"grant_pooled":{"space":"fix","machine":{"named":"desk"}}}"#,
    r#"{"admit_command":{"space":"fix","command":{"named":"test"},"now":true,"admit_as":{"after_stop":{"stopped":"e1"}}}}"#,
    r#"{"hand_run":{"space":"fix","run":{"command":["cargo","test"],"key":{"named":"test"},"working_directory":"/work/fix","env":{"PATH":"/usr/bin"}}}}"#,
    r#"{"follow_run":{"run":"run1"}}"#,
    r#"{"end_run":{"run":"run1","result":{"code":0,"seconds":143}}}"#,
    r#"{"list_demos":{"workspace":null,"purpose":"watch"}}"#,
    r#"{"read_demo_screen":{"workspace":"fix","name":"tui","lines":10}}"#,
    r#"{"send_demo_keys":{"workspace":"fix","name":"tui","keys":"q"}}"#,
    r#"{"stop_demos":{"workspace":"fix","name":"web"}}"#,
    r#"{"start_demo":{"workspace":"fix","start":{"name":"site","command":["npm","run","dev"],"overrides":{"preset":"web","scheme":"https","opener":"open $PORT","ports":["api"]},"queue":true,"launch":"l1","env":{"SHOAL_ORIGIN":"null"}}}}"#,
    r#"{"record_demo_place":{"workspace":"fix","launch":"l1","place":{"host":"zmx","place":"fix-site"}}}"#,
    r#"{"fail_demo_start":{"workspace":"fix","launch":"l1","error":"no terminal host can start demos"}}"#,
    r#"{"open_demo_stream":{"workspace":"fix","name":"tui","terminal":{"size":{"rows":24,"columns":80},"term":"xterm-256color"}}}"#,
    r#"{"list_triggers":{"context":{"checkout":"r1"}}}"#,
    r#"{"pause_trigger":{"context":null,"name":"triage","paused":true}}"#,
    r#"{"run_trigger":{"context":null,"name":"labelled","request":{"headers":[["X-Forgejo-Event","issues"]],"body":"{}"}}}"#,
    r#"{"save_watches":{"space":"12","paths":["r1/pr42","s21/pr:open"],"on":["added","removed"]}}"#,
    r#"{"end_watches":{"paths":["m:offline"]}}"#,
    r#"{"list_watches":{"space":"12"}}"#,
    r#""pair_hub""#,
    r#"{"join_hub":{"via":{"command":["ssh","desk","shoal","daemon","connect"]},"name":"laptop"}}"#,
    r#""leave_hub""#,
    r#"{"update_hub":{"version":"0.40.2"}}"#,
    r#""hub_members""#,
    r#"{"revoke":{"target":"laptop"}}"#,
    r#"{"gateway_client":{"client":"https://quay.example.com"}}"#,
    r#"{"approve_client":{"client":"com.example.quay","account":"HN05"}}"#,
    r#"{"sign_in_device":{"client":"https://quay.example.com","account":"HN05","name":"Quay on iPhone"}}"#,
    r#"{"renew_device":{"renewal":"phone.2.ab.cd"}}"#,
    r#"{"renew_connection":{"connection":"6f1c1d2e-3a4b-4c5d-8e6f-7a8b9c0d1e2f","access":"access-token"}}"#,
    r#""sign_out_device""#,
    r#""list_devices""#,
    r#"{"revoke_devices":{"revocation":{"device":"phone"}}}"#,
    r#"{"rename_hub_member":{"member":"2","name":"desk"}}"#,
    r#""serve_placement""#,
    r#"{"answer_placement":{"number":3,"placement":{"ranked":[{"machine":"m1","reason":"heavy_slot","memory_free":1024}]}}}"#,
    r#"{"link_item":{"space":"fix","kind":"issue","item":"1","relation":"related"}}"#,
    r#"{"relink_space":{"space":"fix","links":{"issues":[{"kind":"issue","url":"https://github.com/o/r/issues/1"}],"prs":[],"opened":[],"related":[],"assignees":[{"url":"https://github.com/o/r/issues/1","account":"agent","added":true}]}}}"#,
    r#"{"unlink_items":{"space":"fix","relation":"assigned","kind":null,"item":null}}"#,
    r#"{"set_pr":{"space":"fix","url":"https://forge.example/team/app/pulls/7","clear":false}}"#,
    r#"{"pr_wait":{"workspace":"fix","timeout_secs":60}}"#,
    r#"{"watch_items":{"space":"fix","selection":{"kind":null,"input":"7"},"timeout_secs":null}}"#,
    r#"{"acknowledge_pr_updates":{"space":"fix","deliveries":["d1"],"messages":[{"id":3,"seq":8}]}}"#,
    r#"{"check_open_pull":{"workspace":"fix","labels":["area/cli"]}}"#,
    r#"{"open_pull":{"workspace":"fix","options":{"title":null,"body":null,"base":null,"draft":true,"labels":[],"reviewers":[],"assignees":[],"milestone":null,"attachments":[]}}}"#,
    r#"{"revert_pull":{"space":"fix","item":"42","options":{"title":null,"body":null,"base":null,"draft":null,"labels":[],"reviewers":[],"assignees":[],"milestone":null,"attachments":[]}}}"#,
    r#"{"open_issue":{"space":{"space":"fix"},"issue":{"title":"Bug","body":"","labels":[],"assignees":[],"milestone":null,"attachments":[]},"link":false,"blockers":["12"]}}"#,
    r#"{"edit_issue_blockers":{"space":{"space":"fix"},"item":"42","changes":{"add":["12","https://forge.example/o/r/pulls/13"],"remove":["14"]}}}"#,
    r#"{"edit_sub_issues":{"space":{"space":"fix"},"item":"42","changes":{"add":["12","https://forge.example/o/r/issues/13"],"remove":["14"]}}}"#,
    r#"{"merge_warning":{"space":{"space":"fix"},"item":"7"}}"#,
    r#"{"merge_path":{"space":"fix"}}"#,
    r#"{"merge_worktrees":{"worktree":{"number":12},"into":{"id":"w3"},"method":"squash","message":"Fix"}}"#,
    r#"{"item_action":{"space":{"space":"fix"},"kind":"pr","item":"7","action":{"action":"merge","method":"squash","delete_branch":false},"confirmed":{"warning":{"subject":"pr7","target":"main","files":["version"]}}}}"#,
    r#"{"list_items":{"repository":"https://forge.example/team/tool","kind":"issue","search":{"state":"open","labels":[],"author":null,"text":"crash","matching":"both","limit":30}}}"#,
    r#"{"labels":{"space":{"space":"fix"},"repository":"team/tool"}}"#,
    r#"{"change_label":{"space":{"space":"fix"},"change":{"edit":{"name":"type/bug","edit":{"name":"type/defect","color":"d73a4a","description":null,"exclusive":true}}}}}"#,
    r##"{"delete_label":{"space":{"space":"fix"},"step":{"confirm":{"plan":{"label":{"id":7,"label":{"name":"type/bug","description":"","color":"#d73a4a","exclusive":false,"source":"repository"}},"uses":{"open_issues":2,"open_prs":1}}}}}}"##,
    r#"{"reviewers":{"checkout":"repo","item":"12"}}"#,
    r#"{"capabilities":{"space":{"space":"talk"},"repository":"other/repo"}}"#,
    r#"{"reactions":{"space":{"space":"talk","repository":"r1"}}}"#,
    r#"{"review_thread":{"space":{"space":"fix"},"item":null,"post":31}}"#,
    r#"{"number_kind":{"space":{"space":"fix"},"number":12}}"#,
    r#"{"issue_details":{"checkout":"repo","item":"12"}}"#,
    r#"{"issue_blockers":{"checkout":"repo","item":"https://forge.example/o/r/issues/12"}}"#,
    r#"{"pull_request":{"space":{"space":"talk"},"item":"7"}}"#,
    r#"{"view_items":{"repository":"https://forge.example/team/tool","selection":{"kind":"pr","input":"12"},"comments":true}}"#,
    r#"{"forge_api":{"space":{"space":"fix"},"request":{"method":"GET","path":"repos/{owner}/{repo}","body":null}}}"#,
    r#"{"forge_download":{"space":{"space":"fix"},"url":"https://forge.example/attachments/a1"}}"#,
    r#"{"select_items":{"checkout":"repo","selection":{"kind":null,"input":"12"},"elsewhere":true}}"#,
    r#"{"check_log":{"space":{"space":"fix"},"selection":{"kind":"pr","input":null},"check":"rust"}}"#,
    r#"{"ci_action":{"space":{"space":"fix"},"item":null,"action":"rerun","checks":["rust"]}}"#,
    r#"{"ci_run_action":{"space":{"space":"fix"},"run":"12","action":"cancel","failed":false}}"#,
    r#"{"view_ci_run":{"space":{"space":"fix"},"run":"12"}}"#,
    r#"{"ci_run_jobs":{"space":{"space":"fix"},"run":"12"}}"#,
    r#"{"ci_run_job_log":{"space":{"space":"fix"},"run":"12","job":{"name":"rust"}}}"#,
    r#"{"list_ci_runs":{"repository":"https://forge.example/team/tool","filter":{"branch":null,"workflow":"ci.yml","limit":10}}}"#,
    r#"{"start_ci_run":{"space":{"space":"fix"},"workflow":null,"branch":null,"inputs":{"level":"high"}}}"#,
    r#"{"approve_ci_runs":{"space":{"space":"fix"},"runs":{"pr":"7"}}}"#,
    r#"{"list_forge_branches":{"space":{"space":"fix"},"merged":false}}"#,
    r#"{"plan_merged_branch_deletion":{"space":{"space":"fix"}}}"#,
    r#"{"delete_forge_branches":{"checkout":"repo","repository":"team/tool","deletion":{"named":{"branches":["old-fix"],"force":true}}}}"#,
    r#"{"reconcile":{"workspace":null,"options":{"repair":true,"stop":false,"acknowledge_stopped":false,"reclaim":false}}}"#,
    r#"{"receive_checkpoint":{"workspace":"fix","from":"laptop","sent":{"branch":"fix","head":"0123456789abcdef0123456789abcdef01234567","commit":"89abcdef0123456789abcdef0123456789abcdef","files_omitted":false,"prerequisite":"fedcba9876543210fedcba9876543210fedcba98","bundled":true}}}"#,
    r#"{"list_alerts":{"recorded_on":"here","to":{"space":{"space":"fix"}},"unread_only":false,"limit":50}}"#,
    r#"{"mark_alerts_read":{"alerts":[{"id":1,"seq":5},{"id":2,"seq":6}],"elsewhere":{"desk":[{"id":3,"seq":9}]}}}"#,
    r#""clear_alerts""#,
    r#"{"watch_alerts":{"recorded_on":{"other":"desk"},"keep_unread":false,"after":{"here":3,"elsewhere":{"desk":7}}}}"#,
    r#"{"send_alert":{"to":{"space":{"space":"part"}},"message":"rebase","attachments":[{"path":"/work/log.txt","title":"Crash log"},{"path":"/work/shot.png"}]}}"#,
    r#"{"withdraw_alert":{"id":4}}"#,
    r#"{"send_copy":{"copy":{"number":4,"delivery":"desk:1","owner":"desk"},"spaces":["part"],"message":"rebase","wake":true}}"#,
    r#"{"withdraw_copy":{"delivery":"desk:1"}}"#,
    r#"{"return_copy":{"delivery":"desk:1","machine":"laptop","read_by":[{"number":7,"id":"part","name":"part"}]}}"#,
    r#"{"git_credential":{"host":"git.example.com"}}"#,
    r#"{"agent_updates":{"space":"fix"}}"#,
    r#"{"wait_agent_updates":{"space":"app-chat"}}"#,
    r#"{"updates_waiting":{"space":"fix"}}"#,
    r#"{"agent_session":{"space":"app-chat"}}"#,
    r#"{"open_thread":{"name":"Which database?","kind":"question","to":"part","from":"planning"}}"#,
    r#"{"open_comment":{"workspace":"part","name":"Unclear name","body":"Call it retries","severity":"should-fix"}}"#,
    r#"{"post":{"thread":4,"post":{"text":"Ada, large","answer":{"post":31,"action":"submit","values":{"name":"Ada"}}},"edits":[12,14],"expected":40}}"#,
    r#"{"amend_post":{"thread":4,"post":2,"text":"Use port 8081","from":"fix","written_in":"plain_text"}}"#,
    r#"{"react_to_post":{"thread":4,"post":2,"reaction":"+1","remove":true,"from":"fix"}}"#,
    r#"{"post_in_chat":{"space":"fix","thread":6}}"#,
    r#"{"alert_in_chat":{"to":{"space":{"space":"part"}},"attachments":[{"path":"/fix/log.txt"}]}}"#,
    r#"{"replied_in_chat":{"space":"fix","prompt":"Use SQLite"}}"#,
    r#"{"forward_thread":{"thread":6,"to":"part","note":"You built the cache"}}"#,
    r#"{"invite_to_thread":{"thread":6,"spaces":["part","0"],"note":"Agree the plan"}}"#,
    r#"{"resolve_thread":{"thread":6,"outcome":"duplicate","of":{"space_number":2,"item":1,"number":"2.1"},"expected":41}}"#,
    r#"{"hold_thread":{"thread":{"space_number":2,"item":6,"number":"2.6"},"reason":"Keep the design note"}}"#,
    r#"{"release_thread":{"thread":6}}"#,
    r#"{"list_threads":{"space":"fix","state":"open","for_user":true}}"#,
    r#"{"show_thread":{"thread":{"space_number":2,"item":6,"number":"2.6"}}}"#,
    r#"{"answered_offer":{"thread":4,"from":"fix"}}"#,
    r#"{"link_thread":{"space":"fix","thread":{"space_number":2,"item":6,"number":"2.6"}}}"#,
    r#"{"unlink_thread":{"space":"fix","thread":{"space_number":2,"item":6,"number":"2.6"}}}"#,
    r#"{"await_post":{"space":"fix","item":6,"after":12,"key":40}}"#,
    r#"{"switch_thread":{"space":"fix","thread":4}}"#,
    r#"{"current_thread":{"space":"fix"}}"#,
    r#"{"add_edits":{"thread":4,"edits":[12,{"space_number":3,"item":2,"number":"3.2"}]}}"#,
    r#"{"remove_edits":{"thread":4,"space":"fix","edits":[12]}}"#,
    r#"{"record_edit":{"edit":{"kind":"edited","path":"/work/fix/lib.rs","hunks":[{"before":3,"lines":{"start":3,"end":4},"removed":["a"],"added":["b"]}]}}}"#,
    r#"{"check_writes":{"paths":["/work/fix/lib.rs"]}}"#,
    r#"{"list_edits":{"filter":{"thread":4,"since":2}}}"#,
    r#"{"edit_diffs":{"filter":{"space":"fix"}}}"#,
    r#"{"claim_edits":{"edits":[12],"thread":4}}"#,
    r#"{"unclaim_edits":{"space":"fix","edits":[12]}}"#,
    r#"{"report_edits":{"paths":["/work/fix/lib.rs"]}}"#,
    r#"{"list_approvals":{"space":null}}"#,
    r#"{"show_approval":{"number":{"space_number":2,"item":7,"number":"2.7"}}}"#,
    r#"{"decide_approval":{"number":{"space_number":2,"item":7,"number":"2.7"},"approve":true,"details":{"reason":"later"}}}"#,
    r#"{"escalate_approval":{"space":"fix","number":{"space_number":2,"item":7,"number":"2.7"}}}"#,
    r#"{"withdraw_approval":{"space":"fix","number":{"space_number":2,"item":7,"number":"2.7"}}}"#,
    r#"{"request_push":{"workspace":"fix","push":{"remote":"origin","destination":"refs/heads/fix","commit":"abc"}}}"#,
    r#"{"pass_on_moved":{"moved":"s1"}}"#,
    r#"{"authorize_action":{"key":"daemon","action":"shoal daemon restart"}}"#,
    r#"{"ask_tool_call":{"call":{"id":"call-1","session":"s1","title":"List files","kind":"execute","input":"{\"command\":\"ls\"}"}}}"#,
    r#"{"authorize_reach":{"action":"shoal stop 3","asking":[{"question":"control","space":"6f1c2c51-0d1e-4c42-9c55-6a4f3c1e2b10"}]}}"#,
    r#"{"port_acquire":{"workspace":"fix","name":"web","request":{"port":8080,"env_var":null,"reason":null,"on_conflict":null}}}"#,
    r#"{"port_release":{"workspace":"fix","name":"web"}}"#,
    r#"{"port_overview":{"workspace":"fix"}}"#,
    r#"{"port_catalog":{"workspace":"fix"}}"#,
    r#"{"secret_acquire":{"workspace":"fix","name":"TOKEN","request":{"reason":"deploy","source":null}}}"#,
    r#"{"secret_release":{"workspace":"fix","name":"TOKEN"}}"#,
    r#"{"secret_catalog":{"workspace":"fix"}}"#,
    r#"{"resource_acquire":{"workspace":"fix","request":{"mode":"read","kind":null,"pool":"devices","name":"default","resource":null,"reason":null,"queue":true}}}"#,
    r#"{"resource_release":{"workspace":"fix","pool":"devices","name":"default"}}"#,
    r#"{"resource_overview":{"workspace":"fix"}}"#,
    r#"{"resource_catalog":{"workspace":"fix"}}"#,
    r#"{"sim_catalog":{"workspace":"fix"}}"#,
    r#"{"sim_overview":{"workspace":null}}"#,
    r#"{"sim_list":{"workspace":"fix"}}"#,
    r#"{"container_catalog":{"workspace":"fix"}}"#,
    r#"{"container_overview":{"workspace":null}}"#,
    r#"{"container_acquire":{"workspace":"fix","reason":"database"}}"#,
    r#"{"container_release":{"workspace":"fix"}}"#,
    r#"{"container_set_up":{"workspace":"fix","for_agent":true}}"#,
    r#"{"container_agent_start":{"workspace":"fix"}}"#,
    r#"{"sim_acquire":{"workspace":"fix","request":{"request_id":"u1","clean":false,"name":"default","profile":null,"device":null,"runtime":null,"reason":null,"queue":false}}}"#,
    r#"{"sim_release":{"workspace":"fix","name":"default"}}"#,
    r#"{"sim_history":{"workspace":null,"limit":20,"before":null}}"#,
    r#"{"subscribe":{"topics":["spaces","threads"]}}"#,
    r#"{"start_workspace":{"repository":"app","name":"fix","issue":"https://forge.example/team/app/issues/42","agent":{"agent":"claude","prompt":null}}}"#,
    r#"{"start_child":{"parent":"fix","name":"part","base":"HEAD"}}"#,
    r#"{"convert":{"space":"fix","mode":"worker","agent":{"agent":"codex","model":"gpt-5","permissions":{"set":{"push":"propose"}},"note":"Focus on the failing test"}}}"#,
];

#[test]
fn every_request_keeps_its_json() {
    let mismatches: Vec<String> = REQUESTS
        .iter()
        .filter_map(|wire| match serde_json::from_str::<Method>(wire) {
            Ok(method) => {
                let written = serde_json::to_string(&method).unwrap_or_default();
                (written != *wire).then(|| format!("{wire}\n  written as {written}"))
            }
            Err(error) => Some(format!("{wire}\n  unreadable: {error}")),
        })
        .collect();
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn merged_branch_deletion_keeps_its_json() {
    let wire =
        r#"{"delete_forge_branches":{"space":{"space":"fix"},"deletion":{"merged":"digest"}}}"#;
    let method: Method = serde_json::from_str(wire).unwrap();
    assert_eq!(serde_json::to_string(&method).unwrap(), wire);
}

#[test]
fn confirming_a_plan_larger_than_one_frame_fits_in_one_request() {
    use crate::branches::{BranchDeletion, BranchPlanDigest};
    let plan: Vec<_> = (0..2000)
        .map(|i| crate::model::BranchTarget {
            repository_id: "repo".into(),
            branch: format!("branch-{i}").into(),
            head: "a".repeat(40).into(),
        })
        .collect();
    assert!(frame(&plan).is_err());
    let method = BranchMethod::DeleteForgeBranches {
        target: RepoTarget::default(),
        deletion: BranchDeletion::Merged(BranchPlanDigest::of(&plan).unwrap()),
    };
    frame(&Method::from(method)).unwrap();
}

#[test]
fn a_directory_change_to_a_checkout_or_back_keeps_its_json() {
    for wire in [
        r#"{"change_directory":{"to":{"checkout":"r3"}}}"#,
        r#"{"change_directory":{"to":{"checkout":null}}}"#,
        r#"{"change_directory":{"to":"previous"}}"#,
    ] {
        let method: Method = serde_json::from_str(wire).unwrap();
        assert_eq!(serde_json::to_string(&method).unwrap(), wire);
    }
}

#[test]
fn a_request_for_a_replica_of_a_worktree_keeps_its_json() {
    for access in [
        r#""widest""#,
        r#"{"exactly":{"access":"write","hold":false}}"#,
    ] {
        let asked = format!(r#"{{"of_worktree":{{"worktree":"tree","access":{access}}}}}"#);
        let wire = format!(r#"{{"send_replica":{{"asked":{asked},"to":"laptop"}}}}"#);
        let method: Method = serde_json::from_str(&wire).unwrap();
        assert_eq!(serde_json::to_string(&method).unwrap(), wire);
    }
}

#[test]
fn a_branch_creation_keeps_its_json() {
    for wire in [
        r#"{"create_branch":{"workspace":"pr-8","branch":{"named":"fix-8"}}}"#,
        r#"{"create_branch":{"workspace":"pr-8","branch":"pull_head"}}"#,
    ] {
        let method: Method = serde_json::from_str(wire).unwrap();
        assert_eq!(serde_json::to_string(&method).unwrap(), wire);
    }
}

#[test]
fn a_workspace_start_keeps_its_json() {
    for wire in [
        r#"{"start_workspace":{"repository":"app","branch":"origin/fix","path":"/work/fix","git_profile":"work"}}"#,
        r#"{"start_workspace":{"repository":"app","typed":"fix/login","base":"main"}}"#,
        r#"{"start_workspace":{"repository":"app","typed":"revert-4","base":"origin/main","parent":"work","id":"revert-4"}}"#,
        r#"{"start_workspace":{"repository":"app","pull_head":{"url":"https://forge.example/team/app/pulls/7","head":{"number":7,"reference":"refs/pull/7/head","commit":"abc"}},"parent":"c1","options":{"skip_setup":true,"disposable":false},"pr":"https://forge.example/team/app/pulls/7","env":{"PATH":"/bin"}}}"#,
    ] {
        let method: Method = serde_json::from_str(wire).unwrap();
        assert_eq!(serde_json::to_string(&method).unwrap(), wire);
    }
}

#[test]
fn every_request_has_its_json_above() {
    let sampled: BTreeSet<String> = REQUESTS
        .iter()
        .filter_map(|wire| serde_json::from_str::<Method>(wire).ok())
        .map(|method| method.name())
        .collect();
    let variants: BTreeSet<String> = [
        variants::<Reattachment>(),
        variants::<DaemonMethod>(),
        variants::<RepositoryMethod>(),
        variants::<WorkspaceMethod>(),
        variants::<SpaceMethod>(),
        variants::<PlaceMethod>(),
        variants::<PermissionMethod>(),
        variants::<ConfigMethod>(),
        variants::<DiffMethod>(),
        variants::<MergingMethod>(),
        variants::<RemovalMethod>(),
        variants::<RecoveryMethod>(),
        variants::<ExecutionMethod>(),
        variants::<AssignmentMethod>(),
        variants::<AgentMethod>(),
        variants::<ChatMethod>(),
        variants::<ConversionMethod>(),
        variants::<LaunchMethod>(),
        variants::<QueueMethod>(),
        variants::<OverviewMethod>(),
        variants::<DemoMethod>(),
        variants::<ItemMethod>(),
        variants::<CiMethod>(),
        variants::<BranchMethod>(),
        variants::<AlertMethod>(),
        variants::<ThreadMethod>(),
        variants::<EditMethod>(),
        variants::<ApprovalMethod>(),
        variants::<PortMethod>(),
        variants::<SecretMethod>(),
        variants::<ResourceMethod>(),
        variants::<SimulatorMethod>(),
        variants::<DeviceMethod>(),
        variants::<ContainerMethod>(),
        variants::<SubscriptionMethod>(),
        variants::<TriggerMethod>(),
        variants::<WatchMethod>(),
        variants::<HubMethod>(),
    ]
    .concat()
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(
        variants.difference(&sampled).collect::<Vec<_>>(),
        Vec::<&String>::new()
    );
    assert_eq!(sampled.len(), REQUESTS.len(), "one request per variant");
}

fn variants<'de, T: Deserialize<'de>>() -> &'static [&'static str] {
    let mut variants: &'static [&'static str] = &[];
    let _ = T::deserialize(VariantProbe(&mut variants));
    variants
}

struct VariantProbe<'a>(&'a mut &'static [&'static str]);

impl<'de> Deserializer<'de> for VariantProbe<'_> {
    type Error = de::value::Error;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
        Err(de::Error::custom("not an enum"))
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        variants: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Self::Error> {
        *self.0 = variants;
        Err(de::Error::custom("variants recorded"))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
        byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct map
        struct identifier ignored_any
    }
}

#[test]
fn a_space_change_requires_at_least_one_field() {
    let empty = SpaceChange::default();
    assert!(empty.checked().is_err(), "{empty:?}");
}

#[test]
fn blocker_reasons_require_an_addition_and_one_line() {
    for (add, reason) in [(false, "wait"), (true, "  "), (true, "two\nlines")] {
        let change = crate::protocol::SpaceChange {
            add_blocker: if add { vec!["i3".into()] } else { Vec::new() },
            remove_blocker: vec!["pr4".into()],
            reason: Some(reason.into()),
            ..Default::default()
        };
        assert!(change.checked().is_err(), "{change:?}");
    }
}
