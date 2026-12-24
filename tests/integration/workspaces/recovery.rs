use super::*;
use rustix::process::{Pid, Signal};
use shoal_core::execution::recovery::SavedKind;

#[test]
fn resume_reconciles_a_quarantined_execution_from_a_saved_handoff() {
    let mut fixture = Fixture::new();
    let workspace = fixture.add("quarantined");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let execution = crashed_execution(&mut fixture, "quarantined");
    let execution = execution["id"].as_str().unwrap();
    let mut paused =
        (fixture.recorded_execution(execution)).expect("the crashed execution is recorded");
    paused.child = None;
    paused.group_id = None;
    fixture.record_execution(&paused);
    fs::write(
        path.join(".shoal.toml"),
        "[agents.profiles.claude]\nresume_command = ['sh', './resume.sh', '{prompt}']\n",
    )
    .unwrap();
    fs::write(path.join("resume.sh"), "printf restored > restored\n").unwrap();
    let id = workspace["id"].as_str().unwrap();
    fixture.save_agent(id, execution, r#"{"agent":"claude","mode":"worker"}"#);

    let output = fixture.run(&[
        "resume",
        &fixture.id("quarantined"),
        "--execution",
        execution,
        "--focus",
    ]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        fs::read_to_string(path.join("restored")).unwrap(),
        "restored"
    );
    let saved = fixture.saved(id);
    assert!(
        saved
            .iter()
            .all(|entry| entry.execution.as_str() != execution),
        "{execution}: {saved:#?}"
    );
    assert!(
        fixture.section(&fixture.id("quarantined"), "usage")["executions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn daemon_restarts_keep_tracked_agents_and_commands_running() {
    let mut fixture = Fixture::with_config(Some(
        "[agents.profiles.claude]\ncommand = ['sh', './agent.sh']\n",
    ));
    let workspace = fixture.add("restarted");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    install_fake_agent(&path);
    let workspace_id = fixture.id("restarted");
    let mut launches = Launch::agent_and_command(
        &fixture,
        &workspace_id,
        &path,
        "touch command-started; while [ ! -f release ]; do sleep 0.1; done; touch command-exited; exit 3",
    );
    let [agent, command] = &mut launches;
    let id = workspace["id"].as_str().unwrap();
    let running = |fixture: &Fixture| {
        fixture.section(&workspace_id, "usage")["executions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|execution| execution["state"] == "running")
            .count()
    };
    // The request is the one `shoal daemon restart` sends a managed daemon.
    let exited = fixture.raw_request(0, 1, serde_json::json!({"exit": "restart"}));
    assert_eq!(exited["type"], "ok", "{exited}");
    assert!(fixture.daemon.child.wait().unwrap().success());
    assert!(agent.exited().is_none(), "{}", agent.printed());
    assert!(command.exited().is_none(), "{}", command.printed());
    let saved = saved_after_exit(&mut fixture, id);
    assert!(saved.is_empty(), "{saved:?}");
    fs::write(path.join("release"), "").unwrap();
    wait_until("command to exit", || path.join("command-exited").exists());
    fixture.restart();
    assert_eq!(
        command.wait_exited().code(),
        Some(3),
        "{}",
        command.printed()
    );
    wait_until("agent to reattach", || running(&fixture) == 1);
    fixture.restart();
    assert!(agent.exited().is_none(), "{}", agent.printed());
    wait_until("agent to reattach after a crash", || running(&fixture) == 1);
    fixture.ok(&["stop", &workspace_id]);
    assert!(agent.wait_exited().success(), "{}", agent.printed());
    let saved = saved_kinds(&fixture.database(), id);
    assert_eq!(saved, [SavedKind::LastSession]);
    assert!(
        fixture.section(&workspace_id, "usage")["executions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(fixture.ok(&["alert", "clear"])["cleared"].as_u64() >= Some(1));
    assert_eq!(fixture.ok(&["alert", "list"]), Value::Array(vec![]));
}

#[test]
fn daemon_stop_and_signals_stop_tracked_agents() {
    let mut fixture = Fixture::with_config(Some(
        "[agents.profiles.claude]\ncommand = ['sh', './agent.sh']\n",
    ));
    let workspace = fixture.add("stopped");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    install_fake_agent(&path);
    let start = |fixture: &Fixture| {
        let _ = fs::remove_file(path.join("agent-started"));
        let agent = fixture
            .command()
            .args([
                "start",
                "--in",
                &fixture.id("stopped"),
                "--here",
                "--agent",
                "claude",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        wait_until("agent to start", || path.join("agent-started").exists());
        agent
    };
    let id = workspace["id"].as_str().unwrap();
    let agent = start(&fixture);
    let output = fixture.run(&["daemon", "stop"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert!(fixture.daemon.child.wait().unwrap().success());
    let output = agent.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let stopped = saved_after_exit(&mut fixture, id);
    assert!(
        !stopped.is_empty() && stopped.iter().all(|kind| *kind == SavedKind::LastSession),
        "{stopped:?}"
    );
    fixture.restart();
    let agent = start(&fixture);
    rustix::process::kill_process(Pid::from_child(&fixture.daemon.child), Signal::TERM).unwrap();
    assert!(fixture.daemon.child.wait().unwrap().success());
    let output = agent.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let saved = saved_after_exit(&mut fixture, id);
    assert!(
        saved.iter().any(|kind| *kind != SavedKind::LastSession),
        "{saved:?}"
    );
}

fn saved_after_exit(fixture: &mut Fixture, id: &str) -> Vec<SavedKind> {
    assert!(fixture.daemon.child.try_wait().unwrap().is_some());
    let path = fixture.root.path().join("state/state.db");
    let db = shoal_store::test_support::open_database(path).unwrap();
    saved_kinds(&db, id)
}

fn saved_kinds(db: &rusqlite::Connection, id: &str) -> Vec<SavedKind> {
    shoal_agents::saved_agents::seeds::saved_in(db, &id.into())
        .unwrap()
        .iter()
        .map(|entry| entry.kind())
        .collect()
}

pub(crate) fn repaired_workspaces(fixture: &Fixture, args: &[&str]) -> Value {
    let reports = recovery_report(fixture, args);
    assert!(
        reports
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["issues"].as_array().unwrap().is_empty()),
        "{reports}"
    );
    reports
}

pub(crate) fn recovery_report(fixture: &Fixture, args: &[&str]) -> Value {
    let mut workspace = None;
    let mut options = serde_json::json!({
        "repair": false, "stop": false, "acknowledge_stopped": false, "reclaim": false
    });
    for arg in args {
        match *arg {
            "--repair" => options["repair"] = true.into(),
            "--stop" => options["stop"] = true.into(),
            "--acknowledge-stopped" => options["acknowledge_stopped"] = true.into(),
            "--reclaim" => options["reclaim"] = true.into(),
            "--all" => {}
            name => workspace = Some(fixture.id(name)),
        }
    }
    let root = fixture.root.path();
    let request = serde_json::json!({
        "protocol": support::daemon_client::protocol(root),
        "id": 1,
        "method": {"reconcile": {"workspace": workspace, "options": options}},
    });
    let response = support::daemon_client::exchange(root, &request);
    assert_eq!(response["type"], "reconciled", "{response}");
    response["data"].clone()
}

#[test]
fn daemon_startup_quarantines_operations_and_retains_claims_across_restarts() {
    let mut fixture = Fixture::with_tools(Some("[resources.lock]\n"), true);
    let states = [
        "preparing",
        "removing",
        "stopping",
        "reconciling",
        "ready",
        "failed",
    ];
    let workspaces: Vec<_> = states.iter().map(|name| fixture.add(name)).collect();
    let port = fixture.ok(&[
        "acquire",
        "port",
        "web",
        "--space",
        &fixture.id("preparing"),
    ]);
    let resource = fixture.ok(&[
        "acquire",
        "resource",
        "lock",
        "--space",
        &fixture.id("preparing"),
    ]);
    let owner = workspaces[0]["id"].as_str().unwrap();
    let simulator = serde_json::json!({
        "id": "simulator", "state": "creating", "workspace_id": owner,
        "last_workspace_id": owner, "device": "type.Phone", "runtime": "runtime.iOS",
        "lease_name": "default", "last_used": 1, "acquirer": {"kind": "user"}
    });
    let statuses = ["requested", "acquired", "busy", "failed", "interrupted"];
    let request = |status: &str, now: &str| {
        let id = statuses
            .iter()
            .position(|arrived| *arrived == status)
            .unwrap()
            + 1;
        serde_json::json!({
            "id": id, "request_id": status, "workspace_id": owner, "status": now,
            "workspace_name": "preparing", "repository_id": "repo", "execution_id": null,
            "requested_at": 1, "updated_at": 1, "attempts": 0,
            "request": {
                "clean": false, "name": "default", "profile": null, "device": null,
                "runtime": null, "reason": "preserve audit", "queue": false
            },
            "action": null, "simulator_id": null, "udid": null, "apps_removed": null,
            "erase_completed": false, "error": null,
            "evicted": [{"id": "recorded-device", "installed_apps": null, "udid": null}]
        })
    };
    fixture.edit_database(|mut db| {
        for (state, workspace) in states.iter().zip(&workspaces) {
            let id = workspace["id"].as_str().unwrap();
            let state: shoal_protocol::state::WorkspaceState =
                serde_json::from_value(serde_json::json!(state)).unwrap();
            shoal_store::test_support::lifecycles::put_workspace_in(&mut db, id, state).unwrap();
            shoal_store::test_support::seeded(&mut db, |tx| {
                shoal_store::test_support::seeds::set_workspace_error(
                    tx,
                    &id.into(),
                    Some("original error"),
                )
            })
            .unwrap();
        }
        let seed = |tx: &shoal_store::Write<'_>| {
            use shoal_protocol::state::ExecutionState::{Running, Unknown};
            let bare = shoal_store::test_support::seeds::bare_execution;
            bare(tx, "execution", &owner.into(), Running)?;
            bare(tx, "legacy", &owner.into(), Unknown)
        };
        shoal_store::test_support::seeded(&mut db, seed).unwrap();
        let put = shoal_store::test_support::put_kept;
        put(&db, "simulators", "simulator", Some(owner), &simulator).unwrap();
        for status in statuses {
            let request = request(status, status);
            put(
                &db,
                "simulator_clean_requests",
                status,
                Some(owner),
                &request,
            )
            .unwrap();
        }
    });
    for restart in 0..2 {
        if restart > 0 {
            fixture.restart();
        }
        for (state, workspace) in states.iter().zip(&workspaces) {
            let inspection = fixture.space(&fixture.id(state));
            let inspection_usage = fixture.section(&fixture.id(state), "usage");
            let saved = &inspection;
            assert_eq!(
                saved["state"],
                if *state == "ready" { "ready" } else { "failed" }
            );
            assert_eq!(
                saved["checkout"]["git_dir"],
                workspace["checkout"]["git_dir"]
            );
            let error = saved["error"].as_str().unwrap();
            match *state {
                "ready" | "failed" => assert_eq!(error, "original error"),
                "removing" => assert!(error.ends_with("removing it again finishes it"), "{error}"),
                _ => assert_eq!(
                    error,
                    "daemon stopped during workspace operation; inspect before cleanup"
                ),
            }
            assert!(
                Path::new(saved["path"].as_str().unwrap())
                    .join("tracked")
                    .exists()
            );
            if *state == "preparing" {
                let executions = inspection_usage["executions"].as_array().unwrap();
                assert_eq!(executions.len(), 2);
                assert!(
                    executions
                        .iter()
                        .all(|execution| execution["state"] == "unknown")
                );
            }
        }
        assert_eq!(
            fixture.ok(&["leases", "port", "--space", &fixture.id("preparing")])["reserved"][0],
            port
        );
        assert_eq!(
            fixture.ok(&["leases", "resource", "--space", &fixture.id("preparing")])["leases"][0],
            resource
        );
        let db = fixture.database();
        let simulators = shoal_store::test_support::kept_records(&db, "simulators").unwrap();
        assert_eq!(simulators, [("simulator".to_owned(), simulator.clone())]);
        let audits =
            shoal_store::test_support::kept_records(&db, "simulator_clean_requests").unwrap();
        assert_eq!(audits.len(), statuses.len());
        for (status, audit) in audits {
            let now = if status == "requested" {
                "interrupted"
            } else {
                &status
            };
            assert_eq!(audit, request(&status, now));
        }
    }
}

/// Join the preparation of `workspace` under way with a request for its
/// hook alone, and follow it until its worker reports that it waits for an
/// earlier run of the hook.
fn follow_until_the_hook_waits(fixture: &Fixture, workspace: &str) {
    use shoal_client::operations::{self, Followed, Following};
    use shoal_protocol::protocol::operations::{
        OperationEvent, OperationRef, OperationSpec, Preparation, Progress, Step,
    };
    use shoal_protocol::space_names::SpaceSelector;
    let app = fixture.connector();
    let hook_only = OperationSpec::Prepare {
        worktree: None,
        workspace: SpaceSelector::id(&workspace.into()),
        steps: Preparation {
            post_setup: true,
            ..Default::default()
        },
    };
    let waiting = Progress::Step {
        step: Step::PostSetupWaiting,
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let operation = operations::start(&app, hook_only, None).await.unwrap();
        let operation = OperationRef::here(operation);
        let mut following = Following::open(&app, operation, 0).await.unwrap();
        loop {
            match following.next().await.unwrap() {
                Followed::Event(OperationEvent { progress, .. }) if progress == waiting => break,
                Followed::Event(_) => {}
                Followed::Ended(ended) => panic!("ended before its hook waited: {ended:?}"),
            }
        }
    });
}

/// The daemon is killed while a preparation's worker runs the post-setup
/// hook. That worker outlives it, and the next daemon's worker repeats the
/// hook only once the first run ended.
#[test]
fn a_restarted_daemon_resumes_a_preparation_at_the_step_it_recorded() {
    let mut fixture = Fixture::new();
    let home = fixture.root.path().to_owned();
    install_test_script(
        fixture.repo.join("post-setup.sh"),
        r#"#!/bin/sh
mkdir "$HOME/hook-running" 2>/dev/null || { echo overlap >> "$HOME/hook-overlaps"; exit 1; }
echo started >> "$HOME/hook-runs"
waited=0
while [ ! -f "$HOME/release" ] && [ "$waited" -lt 3000 ]; do
    sleep 0.1
    waited=$((waited + 1))
done
rmdir "$HOME/hook-running"
echo ended >> "$HOME/hook-ends"
"#,
    );
    commit_resource_config(&fixture.repo, "hooks.post_setup = 'post-setup.sh'\n");
    let written = |name: &str| {
        let text = fs::read_to_string(home.join(name)).unwrap_or_default();
        text.lines().count()
    };
    let mut creating = fixture
        .command()
        .args(support::fixture::stub_start(&[
            fixture.repo.to_str().unwrap(),
            "--branch",
            "resumed",
        ]))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("the hook to start", || written("hook-runs") == 1);
    fixture.restart();
    follow_until_the_hook_waits(&fixture, &fixture.id("resumed"));
    fs::write(home.join("release"), "").unwrap();
    wait_until("the next daemon's worker to repeat the hook", || {
        written("hook-ends") == 2
    });
    assert_eq!(written("hook-overlaps"), 0, "the hook ran beside itself");
    let _ = creating.kill();
    creating.wait().unwrap();
    let resumed = fixture.space(&fixture.id("resumed"));
    assert_eq!(resumed["state"], "ready", "{resumed}");
}

#[test]
fn reconcile_repairs_interrupted_state_and_preserves_work_and_leases() {
    let mut fixture = Fixture::with_config(Some("[resources.lock]\n"));
    let workspace = fixture.add("interrupted");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join("uncommitted"), "preserve me").unwrap();
    let port = fixture.ok(&[
        "acquire",
        "port",
        "web",
        "--space",
        &fixture.id("interrupted"),
    ]);
    let resource = fixture.ok(&[
        "acquire",
        "resource",
        "lock",
        "--space",
        &fixture.id("interrupted"),
    ]);
    let interrupted = fixture.id("interrupted");
    fixture.put_workspace(
        &interrupted,
        shoal_protocol::state::WorkspaceState::Removing,
    );
    assert_eq!(fixture.space(&fixture.id("interrupted"))["state"], "failed");
    let preview = recovery_report(&fixture, &["interrupted"]);
    assert_eq!(preview[0]["directory"], "valid");
    let issue = preview[0]["issues"][0].as_str().unwrap();
    assert!(issue.starts_with(preview[0]["workspace"]["error"].as_str().unwrap()));
    assert_eq!(fixture.space(&fixture.id("interrupted"))["state"], "failed");
    fixture.edit_database(|mut db| {
        shoal_store::test_support::seeded(&mut db, |tx| {
            shoal_store::test_support::seeds::set_workspace_error(tx, &interrupted.into(), None)
        })
        .unwrap();
    });
    let preview = recovery_report(&fixture, &["interrupted"]);
    assert_eq!(preview[0]["issues"].as_array().unwrap().len(), 1);
    let repaired = repaired_workspaces(&fixture, &["interrupted", "--repair"]);
    assert_eq!(repaired[0]["workspace"]["state"], "ready");
    assert_eq!(
        fs::read_to_string(path.join("uncommitted")).unwrap(),
        "preserve me"
    );
    assert_eq!(
        fixture.ok(&["leases", "port", "--space", &fixture.id("interrupted")])["reserved"][0],
        port
    );
    assert_eq!(
        fixture.ok(&["leases", "resource", "--space", &fixture.id("interrupted")])["leases"][0],
        resource
    );
    assert!(
        repaired_workspaces(&fixture, &["interrupted", "--repair"])[0]["changes"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

pub(crate) const OWNER_MARKER: &str = "shoal-workspace";

fn unmark_owner(workspace: &Value) {
    fs::remove_file(
        Path::new(workspace["checkout"]["git_dir"].as_str().unwrap()).join(OWNER_MARKER),
    )
    .unwrap();
}

#[test]
fn the_owner_marker_keeps_a_workspace_verified_across_restarts() {
    let mut fixture = Fixture::with_config(Some("[resources.lock]\n"));
    let workspace = fixture.add("marked");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let marker = Path::new(workspace["checkout"]["git_dir"].as_str().unwrap()).join(OWNER_MARKER);
    assert_eq!(
        fs::read_to_string(&marker).unwrap().trim_end(),
        workspace["worktree_id"].as_str().unwrap()
    );
    fs::write(path.join("dirty"), "preserve me").unwrap();
    let lease = fixture.ok(&[
        "acquire",
        "resource",
        "lock",
        "--space",
        &fixture.id("marked"),
    ]);
    fixture.restart();
    let saved = fixture.space(&fixture.id("marked")).clone();
    assert_eq!(saved["state"], "ready", "{saved}");
    assert!(
        fixture
            .run(&["run", "--workspace", &fixture.id("marked"), "--", "true"])
            .status
            .success()
    );
    assert_eq!(
        fixture.ok(&["leases", "resource", "--space", &fixture.id("marked")])["leases"][0],
        lease
    );
    fs::write(&marker, "another-workspace\n").unwrap();
    let report = recovery_report(&fixture, &["marked", "--repair"]);
    assert_eq!(report[0]["directory"], "unverified");
    assert!(
        !fixture
            .run(&["run", "--workspace", &fixture.id("marked"), "--", "true"])
            .status
            .success()
    );
    assert_eq!(
        fs::read_to_string(path.join("dirty")).unwrap(),
        "preserve me"
    );
}

#[test]
fn adopting_a_workspace_path_again_reclaims_its_unverifiable_worktree() {
    let mut fixture = Fixture::with_config(Some("[resources.lock]\n"));
    let workspace = fixture.add("reclaimed");
    let other = fixture.add("other");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let path_arg = path.to_str().unwrap();
    let marker = Path::new(workspace["checkout"]["git_dir"].as_str().unwrap()).join(OWNER_MARKER);
    fs::write(path.join("dirty"), "preserve me").unwrap();
    let lease = fixture.ok(&[
        "acquire",
        "resource",
        "lock",
        "--space",
        &fixture.id("reclaimed"),
    ]);
    unmark_owner(&workspace);
    fixture.restart();
    assert_eq!(fixture.space(&fixture.id("reclaimed"))["state"], "failed");
    git(path, &["switch", "-q", "-c", "elsewhere"]);
    let refused = fixture.run(&["worktree", "add", "--adopt", path_arg]);
    assert!(!refused.status.success());
    git(path, &["switch", "-q", "reclaimed"]);
    fs::write(
        &marker,
        format!("{}\n", other["worktree_id"].as_str().unwrap()),
    )
    .unwrap();
    let refused = fixture.run(&["worktree", "add", "--adopt", path_arg]);
    assert!(!refused.status.success());
    fs::remove_file(&marker).unwrap();
    let refused = fixture.run(&["worktree", "add", "--adopt", path_arg, "--repo", "missing"]);
    assert!(!refused.status.success());
    assert_eq!(fixture.space(&fixture.id("reclaimed"))["state"], "failed");

    let output = fixture.run(&["worktree", "add", "--adopt", path_arg]);
    assert!(output.status.success(), "{}", printed(&output));
    let reclaimed = fixture.space(&fixture.id("reclaimed")).clone();
    assert_eq!(reclaimed["id"], workspace["id"]);
    assert_eq!(reclaimed["state"], "ready");
    assert_eq!(
        fs::read_to_string(path.join("dirty")).unwrap(),
        "preserve me"
    );
    assert_eq!(
        fixture.ok(&["leases", "resource", "--space", &fixture.id("reclaimed")])["leases"][0],
        lease
    );
    assert!(
        fixture
            .run(&["run", "--workspace", &fixture.id("reclaimed"), "--", "true"])
            .status
            .success()
    );
}

#[test]
fn reconcile_reclaims_unverifiable_worktrees_only_on_explicit_request() {
    let mut fixture = Fixture::with_config(Some("[resources.lock]\n"));
    let workspace = fixture.add("reclaimed");
    let other = fixture.add("other");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let marker = Path::new(workspace["checkout"]["git_dir"].as_str().unwrap()).join(OWNER_MARKER);
    fs::write(path.join("dirty"), "preserve me").unwrap();
    let lease = fixture.ok(&[
        "acquire",
        "resource",
        "lock",
        "--space",
        &fixture.id("reclaimed"),
    ]);
    unmark_owner(&workspace);
    fixture.restart();
    assert_eq!(fixture.space(&fixture.id("reclaimed"))["state"], "failed");
    let report = recovery_report(&fixture, &["reclaimed", "--repair"]);
    assert_eq!(report[0]["directory"], "unverified");
    git(path, &["switch", "-q", "-c", "elsewhere"]);
    let refused = recovery_report(&fixture, &["reclaimed", "--repair", "--reclaim"]);
    assert_eq!(refused[0]["workspace"]["state"], "failed");
    git(path, &["switch", "-q", "reclaimed"]);
    fs::write(
        &marker,
        format!("{}\n", other["worktree_id"].as_str().unwrap()),
    )
    .unwrap();
    let refused = recovery_report(&fixture, &["reclaimed", "--repair", "--reclaim"]);
    assert_eq!(refused[0]["workspace"]["state"], "failed");
    fs::remove_file(&marker).unwrap();
    let reclaimed = repaired_workspaces(&fixture, &["reclaimed", "--repair", "--reclaim"]);
    assert_eq!(reclaimed[0]["workspace"]["state"], "ready");
    assert_eq!(
        fs::read_to_string(&marker).unwrap().trim_end(),
        workspace["worktree_id"].as_str().unwrap()
    );
    assert!(
        fixture
            .run(&["run", "--workspace", &fixture.id("reclaimed"), "--", "true"])
            .status
            .success()
    );
    assert_eq!(
        fixture.ok(&["leases", "resource", "--space", &fixture.id("reclaimed")])["leases"][0],
        lease
    );
    assert_eq!(
        fs::read_to_string(path.join("dirty")).unwrap(),
        "preserve me"
    );
    fixture.restart();
    assert_eq!(fixture.space(&fixture.id("reclaimed"))["state"], "ready");
}

#[test]
fn deleted_worktrees_are_forgotten_even_when_their_metadata_is_unverifiable() {
    let fixture = Fixture::new();
    let mut paths = Vec::new();
    for name in ["deleted", "moved"] {
        let workspace = fixture.add(name);
        unmark_owner(&workspace);
        paths.push(PathBuf::from(workspace["path"].as_str().unwrap()));
    }
    fs::remove_dir_all(&paths[0]).unwrap();
    let elsewhere = fixture.root.path().join("elsewhere");
    git(
        &fixture.repo,
        &[
            "worktree",
            "move",
            paths[1].to_str().unwrap(),
            elsewhere.to_str().unwrap(),
        ],
    );
    let report = recovery_report(&fixture, &["moved", "--repair"]);
    assert!(!report[0]["issues"].as_array().unwrap().is_empty());
    assert!(
        !fixture
            .run(&["rm", "--wait", &fixture.id("moved"), "--yes"])
            .status
            .success()
    );
    assert!(elsewhere.join("tracked").exists());
    fixture.remove_deleted("deleted");
    let names: Vec<_> = fixture
        .ok(&["list"])
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["name"].clone())
        .collect();
    assert_eq!(names, ["moved"]);
}

#[test]
fn reconcile_detects_moved_and_replaced_worktrees_without_deleting_data() {
    let fixture = Fixture::new();
    let workspace = fixture.add("original");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join("dirty"), "saved").unwrap();
    let moved = fixture.root.path().join("moved workspace");
    git(
        &fixture.repo,
        &[
            "worktree",
            "move",
            path.to_str().unwrap(),
            moved.to_str().unwrap(),
        ],
    );
    let report = recovery_report(&fixture, &["original", "--repair"]);
    assert_eq!(report[0]["directory"], "moved");
    let preview = recovery_report(&fixture, &["original"]);
    assert_eq!(preview[0]["issues"], report[0]["issues"]);
    assert_eq!(preview[0]["issues"].as_array().unwrap().len(), 1);
    assert!(
        !fixture
            .run(&["rm", "--wait", &fixture.id("original")])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(moved.join("dirty")).unwrap(), "saved");
    git(
        &fixture.repo,
        &[
            "worktree",
            "move",
            moved.to_str().unwrap(),
            path.to_str().unwrap(),
        ],
    );
    repaired_workspaces(&fixture, &["original", "--repair"]);
    // Replace the admin directory at its SAME path, proving pathname checks alone
    // are insufficient. Git re-creates it without Shoal's owner marker.
    let admin = Path::new(workspace["checkout"]["git_dir"].as_str().unwrap());
    let old = fixture.root.path().join("old-admin");
    fs::rename(admin, &old).unwrap();
    fs::create_dir(admin).unwrap();
    for entry in fs::read_dir(&old).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() && entry.file_name() != OWNER_MARKER {
            fs::copy(entry.path(), admin.join(entry.file_name())).unwrap();
        }
    }
    let report = recovery_report(&fixture, &["original", "--repair"]);
    assert_eq!(report[0]["directory"], "unverified");
    assert!(
        !fixture
            .run(&["rm", &fixture.id("original"), "--yes"])
            .status
            .success()
    );
    assert!(
        !fixture
            .run(&["run", "--workspace", &fixture.id("original"), "--", "true"])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(path.join("dirty")).unwrap(), "saved");
}

#[test]
fn deleted_worktrees_are_forgotten_with_their_resources_but_moved_ones_are_kept() {
    let mut fixture = Fixture::with_config(Some("[resources.lock]\ncapacity = 3\n"));
    let mut paths = Vec::new();
    for name in ["directory-only", "git-removed", "moved"] {
        let workspace = fixture.add(name);
        commit_file(Path::new(workspace["path"].as_str().unwrap()), name, name);
        fixture.ok(&["acquire", "port", "web", "--space", &fixture.id(name)]);
        fixture.ok(&["acquire", "resource", "lock", "--space", &fixture.id(name)]);
        paths.push(PathBuf::from(workspace["path"].as_str().unwrap()));
    }
    fs::remove_dir_all(&paths[0]).unwrap();
    git(
        &fixture.repo,
        &["worktree", "remove", paths[1].to_str().unwrap()],
    );
    let elsewhere = fixture.root.path().join("elsewhere");
    git(
        &fixture.repo,
        &[
            "worktree",
            "move",
            paths[2].to_str().unwrap(),
            elsewhere.to_str().unwrap(),
        ],
    );
    fixture.restart();
    let mut last_names = Vec::new();
    try_wait_for(|| {
        let names: Vec<String> = fixture
            .ok(&["list"])
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["name"].as_str().unwrap().to_owned())
            .collect();
        last_names = names.clone();
        (names == ["moved"]).then_some(())
    })
    .unwrap_or_else(|| panic!("deleted worktrees remain: {last_names:?}"));
    assert_eq!(fixture.space(&fixture.id("moved"))["state"], "failed");
    assert!(
        !fixture
            .run(&["rm", "--wait", &fixture.id("moved")])
            .status
            .success()
    );
    assert_eq!(
        fixture
            .ok(&["leases", "port", "--all"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        fixture
            .ok(&["leases", "resource", "--all"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let worktrees = git(&fixture.repo, &["worktree", "list", "--porcelain"]);
    for (name, path) in ["directory-only", "git-removed"].iter().zip(&paths) {
        assert!(!git(&fixture.repo, &["rev-parse", &format!("refs/heads/{name}")]).is_empty());
        assert!(!worktrees.contains(path.to_str().unwrap()), "{worktrees}");
    }
    let workspace = fixture.add("explicit");
    commit_file(
        Path::new(workspace["path"].as_str().unwrap()),
        "explicit",
        "work",
    );
    fs::remove_dir_all(workspace["path"].as_str().unwrap()).unwrap();
    fixture.remove_deleted("explicit");
    assert!(!git(&fixture.repo, &["rev-parse", "refs/heads/explicit"]).is_empty());

    let missing_parent = fixture.add("missing-parent");
    let missing_path = PathBuf::from(missing_parent["path"].as_str().unwrap());
    commit_file(&missing_path, "missing-parent", "work");
    fixture.ok(&[
        "acquire",
        "port",
        "web",
        "--space",
        &fixture.id("missing-parent"),
    ]);
    fixture.ok(&[
        "acquire",
        "resource",
        "lock",
        "--space",
        &fixture.id("missing-parent"),
    ]);
    git(
        &fixture.repo,
        &["worktree", "remove", missing_path.to_str().unwrap()],
    );
    fs::remove_dir_all(missing_path.parent().unwrap()).unwrap();
    fixture.remove_deleted("missing-parent");
    assert!(!git(&fixture.repo, &["rev-parse", "refs/heads/missing-parent"]).is_empty());

    assert_eq!(
        fixture
            .ok(&["leases", "port", "--all"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        fixture
            .ok(&["leases", "resource", "--all"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn reconcile_stops_identity_verified_orphans_after_wrapper_death() {
    let fixture = Fixture::new();
    fixture.add("orphan");
    let mut wrapper = fixture
        .command()
        .args(["run", "--workspace", &fixture.id("orphan"), "--"])
        .args(READABLE_SLEEP)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let execution = wait_registered_execution(&fixture, "orphan");
    wrapper.kill().unwrap();
    wrapper.wait().unwrap();
    wait_until("orphan execution to become unknown", || {
        fixture.section(&fixture.id("orphan"), "usage")["executions"][0]["state"] == "unknown"
    });
    let report = recovery_report(&fixture, &["orphan", "--repair"]);
    assert!(
        report[0]["executions"][0]["processes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["pid"] == execution["child"]["pid"])
    );
    assert_eq!(
        fixture.section(&fixture.id("orphan"), "usage")["executions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    repaired_workspaces(
        &fixture,
        &["orphan", "--repair", "--stop", "--acknowledge-stopped"],
    );
    assert_eq!(
        fixture.section(&fixture.id("orphan"), "usage")["executions"],
        serde_json::json!([])
    );
    assert_eq!(fixture.space(&fixture.id("orphan"))["state"], "ready");
}

/// Unlike a record without a wrapper, its wrapper born during the test keeps
/// the runner's older processes with unreadable environments out of the
/// evidence.
fn crashed_execution(fixture: &mut Fixture, workspace: &str) -> Value {
    let mut wrapper = fixture
        .command()
        .args(["run", "--workspace", &fixture.id(workspace), "--"])
        .args(READABLE_SLEEP)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let execution = wait_registered_execution(fixture, workspace);
    fixture.daemon.kill();
    wrapper.kill().unwrap();
    wrapper.wait().unwrap();
    let group = support::pid(execution["child"]["pid"].as_u64().unwrap() as u32);
    let _ = rustix::process::kill_process_group(group, Signal::KILL);
    fixture.restart();
    execution
}

#[test]
fn reconcile_recovers_a_daemon_crash_and_keeps_its_leases() {
    let mut fixture = Fixture::new();
    fixture.add("crash");
    let port = fixture.ok(&["acquire", "port", "web", "--space", &fixture.id("crash")]);
    crashed_execution(&mut fixture, "crash");
    let report = recovery_report(&fixture, &["crash"]);
    assert_eq!(report[0]["executions"][0]["state"], "unknown");
    repaired_workspaces(&fixture, &["crash", "--repair", "--acknowledge-stopped"]);
    assert_eq!(
        fixture.ok(&["leases", "port", "--space", &fixture.id("crash")])["reserved"][0],
        port
    );
}

#[test]
fn a_finished_command_stops_the_detached_children_it_leaves() {
    let fixture = Fixture::new();
    let workspace = fixture.add("detached");
    let script = "import pathlib, subprocess, sys; child = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)'], start_new_session=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); pathlib.Path('child-pid').write_text(str(child.pid))";
    let output = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("detached"),
        "--",
        "python3",
        "-c",
        script,
    ]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(
        fixture.section(&fixture.id("detached"), "usage")["executions"],
        serde_json::json!([])
    );
    let pid = fs::read_to_string(Path::new(workspace["path"].as_str().unwrap()).join("child-pid"))
        .unwrap();
    assert!(
        !process_running(pid.parse().unwrap()),
        "the command's detached child survived its exit"
    );
}

#[test]
fn manual_removal_stops_recorded_orphans_before_releasing_resources() {
    let fixture = Fixture::with_config(Some("[resources.lock]\n"));
    fixture.add("orphan");
    fixture.ok(&[
        "acquire",
        "resource",
        "lock",
        "--space",
        &fixture.id("orphan"),
    ]);
    let mut wrapper = fixture
        .command()
        .args(["run", "--workspace", &fixture.id("orphan"), "--"])
        .args(READABLE_SLEEP)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let execution = wait_registered_execution(&fixture, "orphan");
    wrapper.kill().unwrap();
    wrapper.wait().unwrap();
    wait_until("orphan execution to become unknown", || {
        fixture.section(&fixture.id("orphan"), "usage")["executions"][0]["state"] == "unknown"
    });
    fixture.ok(&["rm", "--wait", &fixture.id("orphan")]);
    assert_eq!(
        fixture.ok(&["leases", "resource", "--all"]),
        serde_json::json!([])
    );
    let pid = execution["child"]["pid"].as_u64().unwrap() as u32;
    assert!(!process_running(pid), "owned child survived removal");
}

#[test]
fn reconcile_all_reports_each_workspace_independently() {
    let fixture = Fixture::new();
    let healthy = fixture.add("healthy");
    let missing = fixture.add("missing");
    fs::remove_dir_all(missing["path"].as_str().unwrap()).unwrap();
    let reports = recovery_report(&fixture, &["--all", "--repair"]);
    let log = fixture.run(&["--json", "log", missing["id"].as_str().unwrap()]);
    let log = String::from_utf8_lossy(&log.stdout);
    let reports = reports.as_array().unwrap();
    let report = |id: &Value| (reports.iter()).find(|report| report["workspace"]["id"] == *id);
    let healthy = report(&healthy["id"]).unwrap_or_else(|| panic!("{reports:?}"));
    assert_eq!(healthy["workspace"]["state"], "ready", "{reports:?}");
    // The daemon's deleted-worktree cleanup may remove the workspace first.
    // The repair then reports that removal instead of failing the workspace,
    // or no longer lists it.
    let Some(missing_report) = report(&missing["id"]) else {
        assert_eq!(reports.len(), 1, "{reports:?}\n{log}");
        let status = fixture.run(&["status", missing["id"].as_str().unwrap()]);
        assert!(names_a_removal(&printed(&status).to_string()), "{log}");
        return;
    };
    assert_eq!(reports.len(), 2, "{reports:?}\n{log}");
    let failed = missing_report["workspace"]["state"] == "failed";
    assert!(
        failed || names_a_removal(&missing_report["issues"].to_string()),
        "{reports:?}\n{log}"
    );
}

#[test]
fn reconcile_preserves_connected_commands_until_stop_is_explicit() {
    let fixture = Fixture::new();
    fixture.add("connected");
    let port = fixture.ok(&[
        "acquire",
        "port",
        "web",
        "--space",
        &fixture.id("connected"),
    ]);
    let mut wrapper = fixture
        .command()
        .args(["run", "--workspace", &fixture.id("connected"), "--"])
        .args(READABLE_SLEEP)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_registered_execution(&fixture, "connected");
    let report = repaired_workspaces(&fixture, &["connected", "--repair"]);
    assert_eq!(report[0]["executions"][0]["connected"], true);
    assert_eq!(report[0]["executions"][0]["cleared"], false);
    assert!(wrapper.try_wait().unwrap().is_none());
    repaired_workspaces(&fixture, &["connected", "--repair", "--stop"]);
    wrapper.wait().unwrap();
    assert_eq!(
        fixture.section(&fixture.id("connected"), "usage")["executions"],
        serde_json::json!([])
    );
    assert_eq!(
        fixture.ok(&["leases", "port", "--space", &fixture.id("connected")])["reserved"][0],
        port
    );
}

#[test]
fn stopping_disconnected_execution_does_not_hold_up_other_workspaces() {
    let fixture = Fixture::new();
    let orphan = fixture.add("orphan");
    fixture.add("other");
    let root = Path::new(orphan["path"].as_str().unwrap());
    let script = r#"
import pathlib, signal, sys, time
root = pathlib.Path.cwd()
def stopping(*_):
    (root / 'stopping').touch()
    while not (root / 'other-ran').exists():
        time.sleep(0.01)
    (root / 'saw-other').touch()
    sys.exit(0)
signal.signal(signal.SIGTERM, stopping)
(root / 'ready').touch()
time.sleep(30)
"#;
    let mut wrapper = fixture
        .command()
        .args([
            "run",
            "--workspace",
            &fixture.id("orphan"),
            "--",
            "python3",
            "-c",
            script,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_registered_execution(&fixture, "orphan");
    wait_until("orphan ready signal", || root.join("ready").exists());
    wrapper.kill().unwrap();
    wrapper.wait().unwrap();
    wait_until("orphan execution to become unknown", || {
        fixture.section(&fixture.id("orphan"), "usage")["executions"][0]["state"] == "unknown"
    });
    let mut stopping = fixture
        .command()
        .args(["stop", &fixture.id("orphan")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("orphan stopping signal", || root.join("stopping").exists());
    let marker = root.join("other-ran");
    let output = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("other"),
        "--",
        "touch",
        marker.to_str().unwrap(),
    ]);
    assert!(output.status.success());
    stopping.wait().unwrap();
    assert!(
        root.join("saw-other").exists(),
        "other workspace was blocked until orphan was forcibly killed"
    );
}

#[test]
#[ignore = "manual release-mode measurement"]
#[expect(
    clippy::disallowed_macros,
    reason = "an ignored benchmark run with --nocapture"
)]
fn benchmark_daemon_reads() {
    let fixture = Fixture::new();
    for name in ["bench0", "bench1", "bench2", "bench3"] {
        fixture.add(name);
    }
    let protocol = fixture.protocol();
    println!("method,clients,requests_per_s,p50_us,p95_us,p99_us");
    for (method, argument, body) in [
        ("inspect_workspace", "workspace", "inspection"),
        ("space_status", "space", "space_status"),
    ] {
        for clients in [1, 16] {
            let start = Instant::now();
            let mut latencies = thread::scope(|scope| {
                let mut tasks = Vec::new();
                for client in 0..clients {
                    let fixture = &fixture;
                    tasks.push(scope.spawn(move || {
                        let mut samples = Vec::new();
                        for _ in 0..100 {
                            let start = Instant::now();
                            let response = fixture.raw_request(
                                protocol,
                                1,
                                serde_json::json!({method: {argument: format!("bench{}", client % 4)}}),
                            );
                            assert_eq!(response["type"], body, "{response}");
                            if method == "space_status" {
                                assert!(response["data"]["diff_error"].is_null(), "{response}");
                            }
                            samples.push(start.elapsed().as_micros());
                        }
                        samples
                    }));
                }
                tasks
                    .into_iter()
                    .flat_map(|task| task.join().unwrap())
                    .collect::<Vec<_>>()
            });
            let elapsed = start.elapsed().as_secs_f64();
            latencies.sort_unstable();
            println!(
                "{method},{clients},{:.0},{},{},{}",
                latencies.len() as f64 / elapsed,
                latencies[latencies.len() / 2],
                latencies[latencies.len() * 95 / 100],
                latencies[latencies.len() * 99 / 100]
            );
        }
    }
}
