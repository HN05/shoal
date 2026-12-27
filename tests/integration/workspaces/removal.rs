use super::chats::start_test_chat;
use super::forge::wait_removed;
use super::zmx::wait_zmx_sessions_ended;
use super::*;

#[test]
fn cleanup_removes_idle_candidates_on_request() {
    let fixture = Fixture::new();
    let clean = fixture.add("clean");
    let dirty = fixture.add("dirty");
    fs::write(
        Path::new(dirty["path"].as_str().unwrap()).join("work"),
        "keep",
    )
    .unwrap();
    let binary = support::shoal_binary();
    let denied = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("dirty"),
        "--",
        binary,
        "cleanup",
    ]);
    assert!(!denied.status.success());
    let (mut talking, _) = start_test_chat(&fixture, "talk");
    let (mut parked, parked_id) = start_test_chat(&fixture, "parked");
    fixture.end_chat_agent(&parked_id);
    parked.wait().unwrap();
    let preview = fixture.ok(&["cleanup", "--dry-run"]);
    assert_eq!(
        preview["removed"],
        serde_json::json!(["clean", "parked"]),
        "{preview}"
    );
    assert_eq!(
        preview["kept"],
        serde_json::json!([
            {"space": "dirty", "reason": {"reason": "dirty"}},
            {"space": "talk", "reason": {"reason": "agent_running"}},
        ])
    );
    assert_eq!(fixture.ok(&["cleanup"])["dry_run"], true);
    assert!(Path::new(clean["path"].as_str().unwrap()).exists());
    let named = fixture.ok(&["cleanup", "spaces", &fixture.id("dirty")]);
    assert_eq!(named["removed"], serde_json::json!([]));
    assert_eq!(named["kept"][0]["space"], "dirty");
    assert!(!fixture.run(&["cleanup", "spaces", "999"]).status.success());
    let report = fixture.ok(&["cleanup", "spaces"]);
    assert_eq!(report["removed"], serde_json::json!(["clean", "parked"]));
    assert_eq!(report["retained"], serde_json::json!([]));
    assert_eq!(report["kept"], serde_json::json!([]));
    assert!(!Path::new(clean["path"].as_str().unwrap()).exists());
    let chats = fixture.ok(&["list", "--chats"]);
    assert_eq!(chats.as_array().unwrap().len(), 1, "{chats}");
    assert_eq!(chats[0]["name"], "talk", "{chats}");
    talking.kill().unwrap();
    talking.wait().unwrap();
    let names: Vec<_> = fixture
        .ok(&["list"])
        .as_array()
        .unwrap()
        .iter()
        .filter(|space| space.get("path").is_some())
        .map(|w| w["name"].clone())
        .collect();
    assert_eq!(names, ["dirty"]);
}

#[test]
fn restore_reopens_a_removed_workspace_with_its_unsaved_files() {
    let fixture = Fixture::new();
    let workspace = fixture.add("scratch");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    fs::write(path.join("notes"), "draft\n").unwrap();
    fixture.ok(&["set", &fixture.id("scratch"), "--name", "Scratch notes"]);
    fixture.ok(&["rm", "--wait", &fixture.id("Scratch notes"), "--yes"]);
    assert!(!path.exists());
    let removed = fixture.ok(&["restore"])["removed"].clone();
    assert_eq!(removed[0]["name"], "Scratch notes");
    assert_eq!(removed[0]["cause"], "manual");

    let restored = fixture.ok(&["restore", &fixture.id("Scratch notes")])["reopened"][0].clone();
    assert_eq!(restored["space"]["name"], "Scratch notes");
    assert_eq!(restored["space"]["branch"], "scratch");
    assert_eq!(restored["space"]["state"], "ready");
    assert_eq!(fs::read_to_string(path.join("notes")).unwrap(), "draft\n");
    assert_eq!(
        fixture.ok(&["restore"])["removed"].clone(),
        serde_json::json!([])
    );
    let missing = fixture.run(&["restore", &fixture.id("missing")]);
    assert!(!missing.status.success());

    // The stub agent's exit took the first checkpoint.
    let checkpoints = fixture.ok(&["restore", &fixture.id("Scratch notes"), "--checkpoint"]);
    assert_eq!(checkpoints[1]["number"], 2, "{checkpoints}");
    assert_eq!(checkpoints[1]["cause"], "removal");
    let checkpoint = fixture.ok(&[
        "checkpoint",
        &fixture.id("Scratch notes"),
        "--name",
        "draft",
    ]);
    assert_eq!(checkpoint["number"], 3);
    fs::write(path.join("notes"), "rewritten\n").unwrap();
    let restored = fixture.ok(&["restore", &fixture.id("Scratch notes"), "--checkpoint", "3"]);
    assert_eq!(restored["replaced"]["number"], 4);
    assert_eq!(fs::read_to_string(path.join("notes")).unwrap(), "draft\n");
    let workspace = fixture.id("Scratch notes");
    for args in [
        &[workspace.as_str(), workspace.as_str(), "--checkpoint", "3"][..],
        &[workspace.as_str(), "--checkpoint", "3", "--discard-agent"],
        &[workspace.as_str(), "--checkpoint", "--now"],
        &["--all", "--checkpoint"],
    ] {
        let refused = fixture.run(&[&["restore"][..], args].concat());
        assert!(!refused.status.success(), "{args:?}");
    }
    let checkpoints = fixture.ok(&["restore", &workspace, "--checkpoint"]);
    assert_eq!(checkpoints.as_array().unwrap().len(), 4, "{checkpoints}");
}

#[test]
fn restore_checks_the_parent_for_every_repository_before_reopening() {
    let fixture = Fixture::new();
    let parent = fixture.add("parent");
    let first = fixture.add("first");
    let other = repository_with(fixture.root.path(), "other", &[("tracked", "other\n")]);
    fixture.ok(&["repo", "add", other.to_str().unwrap()]);
    let second = fixture.started(&["other", "--branch", "second"]);
    let first = first["id"].as_str().unwrap();
    let second = second["id"].as_str().unwrap();
    fixture.ok(&["rm", "--wait", first, second, "--yes"]);

    let parent = format!("s{}", parent["number"]);
    let refused = fixture.run(&["restore", first, second, "--parent", &parent]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains("another repository"), "{error}");
    let listed = fixture.ok(&["restore"]);
    assert_eq!(listed["removed"].as_array().unwrap().len(), 2, "{listed}");
}

#[test]
fn restore_refuses_focus_for_two_agents_before_reopening() {
    let fixture = Fixture::new();
    let (gone, also) = (fixture.add("gone"), fixture.add("also"));
    let ids = [gone["id"].as_str().unwrap(), also["id"].as_str().unwrap()];
    fixture.ok(&[&["rm", "--wait", "--yes"][..], &ids].concat());
    let refused = fixture.run(&[&["restore", "--focus"][..], &ids].concat());
    assert!(!refused.status.success(), "{}", printed(&refused));
    let listed = fixture.ok(&["restore"]);
    assert_eq!(listed["removed"].as_array().unwrap().len(), 2, "{listed}");
}

#[test]
fn restore_refuses_a_live_space_and_keeps_its_stopped_work() {
    let mut fixture = Fixture::new();
    let stopped = fixture.add("stopped");
    fixture.save_stopped_command(&stopped);
    let refused = fixture.run(&["restore", &fixture.id("stopped")]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let error = String::from_utf8_lossy(&refused.stderr);
    let resume = format!("shoal resume s{}", stopped["number"]);
    assert!(error.contains(&resume), "{error}");
    let listed = fixture.ok(&["resume"]);
    assert_eq!(listed["spaces"][0]["saved"]["commands"], 1, "{listed}");
}

#[test]
fn discarding_one_execution_of_several_spaces_is_refused_before_anything_goes() {
    let mut fixture = Fixture::new();
    let (first, second) = (fixture.add("first"), fixture.add("second"));
    fixture.save_stopped_command(&first);
    fixture.save_stopped_command(&second);
    let (first_id, second_id) = (fixture.id("first"), fixture.id("second"));
    let args = [
        "restore",
        &first_id,
        &second_id,
        "--discard-agent",
        "--execution",
        "saved",
    ];
    let refused = fixture.run(&args);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let listed = fixture.ok(&["resume"]);
    assert_eq!(listed["spaces"].as_array().unwrap().len(), 2, "{listed}");
}

#[test]
fn without_a_terminal_resume_lists_stopped_spaces_and_restore_removed_ones() {
    let mut fixture = Fixture::new();
    let stopped = fixture.add("stopped");
    fixture.add("gone");
    fixture.ok(&["rm", "--wait", &fixture.id("gone"), "--yes"]);
    fixture.save_stopped_command(&stopped);
    let listed = fixture.ok(&["resume"]);
    assert_eq!(listed["spaces"][0]["space"]["name"], "stopped", "{listed}");
    assert_eq!(listed["spaces"][0]["saved"]["commands"], 1, "{listed}");
    assert_eq!(listed["spaces"].as_array().unwrap().len(), 1, "{listed}");
    let listed = fixture.ok(&["restore"]);
    assert_eq!(listed["removed"][0]["name"], "gone", "{listed}");
    assert_eq!(
        listed["removed"][0]["worktree"]["checkpoint"]["number"], 1,
        "{listed}"
    );

    // The stopped command comes back with its space's agent.
    let resumed = fixture.ok(&["resume", "--all"]);
    assert_eq!(restored_names(&resumed), ["stopped"], "{resumed}");
    assert_eq!(resumed.get("reopened"), None, "{resumed}");
    let listed = fixture.ok(&["restore"]);
    assert_eq!(listed["removed"][0]["name"], "gone", "{listed}");
}

#[test]
fn restore_lists_removed_workspaces_beyond_one_protocol_frame() {
    let mut fixture = Fixture::new();
    fixture.add("scratch");
    fixture.ok(&["rm", "--wait", &fixture.id("scratch"), "--yes"]);
    // Copies of the record with long checkpoint names add up to more than
    // the 64 KiB frame.
    fixture.edit_database(|db| {
        let kept = |kind| shoal_store::test_support::kept_records(&db, kind).unwrap();
        let [(_, removed)] = kept("removed_spaces").try_into().unwrap();
        let [(_, mut record)] = kept("removal_records").try_into().unwrap();
        record["worktree"]["checkpoint"]["name"] = "x".repeat(2000).into();
        for n in 1..=40 {
            let copy = format!("copy-{n}");
            let put = |kind, mut record: serde_json::Value| {
                record["space_id"] = copy.clone().into();
                shoal_store::test_support::put_kept(&db, kind, &copy, Some(&copy), &record)
                    .unwrap();
            };
            let mut newer = removed.clone();
            newer["sequence"] = (removed["sequence"].as_i64().unwrap() + n).into();
            put("removed_spaces", newer);
            record["name"] = copy.clone().into();
            put("removal_records", record.clone());
        }
    });
    let removed = fixture.ok(&["restore"])["removed"].clone();
    let names: Vec<_> = removed
        .as_array()
        .unwrap()
        .iter()
        .map(|workspace| workspace["name"].as_str().unwrap().to_owned())
        .collect();
    let expected: Vec<_> = (1..=40)
        .rev()
        .map(|n| format!("copy-{n}"))
        .chain(["scratch".to_owned()])
        .collect();
    assert_eq!(names, expected);
}

#[test]
fn restore_pickers_reopen_the_picked_workspace_and_return_to_the_picked_checkpoint() {
    let fixture = Fixture::new();
    let picked = fixture.add("picked");
    fixture.add("kept");
    let path = Path::new(picked["path"].as_str().unwrap()).to_owned();
    fs::write(path.join("notes"), "draft\n").unwrap();
    fixture.ok(&["rm", "--wait", &fixture.id("picked"), "--yes"]);
    fixture.ok(&["rm", "--wait", &fixture.id("kept"), "--yes"]);

    // A resumed agent still running would refuse the checkpoint's restore.
    let (output, rows) = fixture.pick(
        &["restore", "--no-resume"],
        picked["id"].as_str().unwrap(),
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    let rows = rows.lines().collect::<Vec<_>>();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(
        rows[1].starts_with(&format!("{}\t", picked["id"].as_str().unwrap())),
        "{rows:?}"
    );
    assert_eq!(fs::read_to_string(path.join("notes")).unwrap(), "draft\n");
    let removed = fixture.ok(&["restore"])["removed"].clone();
    let names: Vec<_> = removed
        .as_array()
        .unwrap()
        .iter()
        .map(|w| &w["name"])
        .collect();
    assert_eq!(names, ["kept"]);

    let draft = fixture.ok(&["checkpoint", &fixture.id("picked"), "--name", "draft"]);
    let number = draft["number"].to_string();
    fs::write(path.join("notes"), "rewritten\n").unwrap();
    let (output, rows) = fixture.pick(
        &["restore", &fixture.id("picked"), "--checkpoint"],
        &number,
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    let rows = rows.lines().collect::<Vec<_>>();
    assert!(
        rows.iter()
            .any(|row| row.starts_with(&format!("{number}\t")) && row.ends_with("  draft")),
        "{rows:?}"
    );
    assert_eq!(fs::read_to_string(path.join("notes")).unwrap(), "draft\n");
}

struct RemovedWithAgent {
    fixture: Fixture,
    path: PathBuf,
    execution: String,
}

impl RemovedWithAgent {
    fn new() -> Self {
        let fixture = Fixture::with_config(Some(
            "[agents.profiles.claude]\ncommand = ['sh', './agent.sh']\nresume_command = ['sh', './resume.sh']\n",
        ));
        // A restore queues its agents only where a host can start them.
        install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
        let workspace = fixture.add("removed");
        let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
        install_fake_agent(&path);
        fs::write(path.join("resume.sh"), "touch resumed\n").unwrap();
        let workspace_id = fixture.id("removed");
        let mut launches = Launch::agent_and_command(
            &fixture,
            &workspace_id,
            &path,
            "touch command-started; while :; do sleep 1; done",
        );
        fixture.ok(&["rm", "--wait", &workspace_id, "--yes"]);
        for launch in &mut launches {
            launch.wait_exited();
        }
        assert!(!path.exists());
        let removed = fixture.ok(&["restore"])["removed"].clone();
        let agents = removed[0]["agents"].as_array().unwrap();
        assert_eq!(agents.len(), 1, "{removed}");
        assert_eq!(agents[0]["record"]["agent"], "claude");
        let execution = agents[0]["execution"].as_str().unwrap().to_owned();
        Self {
            fixture,
            path,
            execution,
        }
    }

    fn restore(&self, args: &[&str]) -> (Value, Value) {
        let id = self.fixture.id("removed");
        let restored = self
            .fixture
            .ok(&[&["restore", id.as_str()][..], args].concat());
        let reopened = restored["reopened"][0].clone();
        assert_eq!(reopened["warnings"], serde_json::json!([]), "{restored}");
        assert_eq!(reopened["space"]["path"], self.path.to_str().unwrap());
        (restored, reopened)
    }

    fn saved(&self, reopened: &Value) -> Vec<String> {
        let saved = self
            .fixture
            .saved(reopened["space"]["id"].as_str().unwrap());
        (saved.into_iter())
            .filter(|entry| entry.kind() != shoal_core::execution::recovery::SavedKind::LastSession)
            .map(|entry| entry.execution.to_string())
            .collect()
    }
}

#[test]
fn restoring_a_removed_workspace_queues_the_agent_its_removal_stopped() {
    let removed = RemovedWithAgent::new();
    let (restored, reopened) = removed.restore(&[]);
    let queued = restored["queued"].as_array().unwrap();
    assert_eq!(queued.len(), 1, "{restored}");
    assert_eq!(queued[0]["kind"], "restore", "{restored}");
    assert_eq!(
        queued[0]["execution"],
        removed.execution.as_str(),
        "{restored}"
    );
    assert_eq!(reopened.get("agents_saved"), None, "{restored}");
    wait_zmx_sessions_ended(removed.fixture.root.path());
}

#[test]
fn restoring_a_removed_workspace_without_agents_keeps_them_for_a_later_resume() {
    let removed = RemovedWithAgent::new();
    let (restored, reopened) = removed.restore(&["--no-resume"]);
    assert_eq!(restored["queued"], serde_json::json!([]), "{restored}");
    assert_eq!(reopened["agents_saved"], true, "{restored}");
    assert_eq!(
        removed.saved(&reopened),
        std::slice::from_ref(&removed.execution)
    );
    let resumed = removed
        .fixture
        .run(&["resume", &removed.fixture.id("removed"), "--focus"]);
    assert!(resumed.status.success(), "{}", printed(&resumed));
    assert!(removed.path.join("resumed").exists());
    assert!(removed.saved(&reopened).is_empty());
}

#[test]
fn discard_agent_drops_the_agents_a_reopened_workspace_kept() {
    let removed = RemovedWithAgent::new();
    let (_, reopened) = removed.restore(&["--no-resume"]);
    let id = reopened["space"]["id"].as_str().unwrap();
    let discarded = removed.fixture.ok(&["restore", id, "--discard-agent"]);
    assert_eq!(
        discarded["discarded"],
        serde_json::json!([removed.execution]),
        "{discarded}"
    );
    assert!(removed.saved(&reopened).is_empty());
    assert!(Path::new(reopened["space"]["path"].as_str().unwrap()).is_dir());
    assert_eq!(
        support::queued_entries(removed.fixture.ok(&["queue"])),
        serde_json::json!([])
    );
}

#[test]
fn removal_accepts_switched_branch_but_refuses_replaced_repository() {
    let fixture = Fixture::new();
    let workspace = fixture.add("switched");
    let path = Path::new(workspace["path"].as_str().unwrap());
    git(path, &["switch", "-c", "my-branch"]);
    fixture.ok(&["rm", "--wait", &fixture.id("switched")]);
    assert_eq!(
        git(
            &fixture.repo,
            &[
                "for-each-ref",
                "--format=%(refname)",
                "refs/heads/my-branch"
            ]
        ),
        ""
    );

    let workspace = fixture.add("replaced");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let moved = fixture.root.path().join("original-worktree");
    fs::rename(path, moved).unwrap();
    fs::create_dir(path).unwrap();
    git(path, &["init", "-b", "main"]);
    fs::write(path.join("precious"), "keep me").unwrap();
    let output = fixture.run(&["rm", "--wait", &fixture.id("replaced")]);
    assert!(!output.status.success());
    assert_eq!(
        fs::read_to_string(path.join("precious")).unwrap(),
        "keep me"
    );
}

#[test]
fn removal_asks_before_deleting_a_worktree_git_no_longer_knows() {
    let fixture = Fixture::new();
    let workspace = fixture.add("disowned");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let admin_dir = git(path, &["rev-parse", "--absolute-git-dir"]);
    fs::remove_dir_all(admin_dir.trim_end()).unwrap();
    let id = fixture.id("disowned");
    let refused = fixture.run(&["rm", "--wait", &id]);
    assert!(!refused.status.success());
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("pass --yes"), "{}", printed(&refused));
    assert!(path.exists());
    let removed = fixture.ok(&["rm", "--wait", &id, "--yes"]);
    assert_eq!(removed["disowned"], true, "{removed}");
    assert!(!path.exists());
}

#[test]
fn removal_goes_on_in_the_background_once_its_checks_pass() {
    let fixture = Fixture::new();
    let workspace = fixture.add("dirty");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    fs::write(path.join("untracked"), "keep me").unwrap();
    let id = workspace["id"].as_str().unwrap();
    assert!(!fixture.run(&["rm", id]).status.success());
    assert_eq!(fixture.space(id)["state"], "ready");
    let started = fixture.ok(&["rm", id, "--yes"]);
    assert_eq!(started["background"]["children"], serde_json::json!([]));
    assert!(started.get("removed").is_none(), "{started}");
    wait_removed(&fixture, "dirty");
    assert!(!path.exists());
}

#[test]
fn a_worktree_merges_into_another_and_outlives_the_absorb_of_its_space() {
    let fixture = Fixture::new();
    let taker = fixture.add("taker");
    let worker = fixture.add("worker");
    let worker_path = Path::new(worker["path"].as_str().unwrap()).to_owned();
    let taker_path = Path::new(taker["path"].as_str().unwrap()).to_owned();
    commit_file(&worker_path, "feature", "feature\n");
    fs::write(worker_path.join("notes"), "unsaved\n").unwrap();
    let (worker_id, taker_id) = (fixture.id("worker"), fixture.id("taker"));
    let number = |id: &str| {
        let number = &fixture.space(id)["accesses"][0]["worktree"]["number"];
        format!("w{number}")
    };
    let (from, into) = (number(&worker_id), number(&taker_id));

    let merged = fixture.ok(&["merge", &from, "--into", &into]);

    assert_eq!(merged["carried"], serde_json::json!(["notes"]));
    let feature = git(&worker_path, &["rev-parse", "HEAD"]);
    assert_eq!(git(&taker_path, &["rev-parse", "HEAD"]), feature);
    let notes = fs::read_to_string(taker_path.join("notes")).unwrap();
    assert_eq!(notes, "unsaved\n");

    let absorb = |arguments: &[&str]| {
        let command = [&["absorb", &worker_id], arguments].concat();
        fixture.run(&command)
    };
    let top_level = absorb(&["--force"]);
    assert!(!top_level.status.success());
    let not_done = absorb(&["--into", &taker_id]);
    assert!(!not_done.status.success());

    commit_file(&worker_path, "later", "later\n");
    fixture.ok(&["done", &worker_id]);
    let absorbed = fixture.ok(&["absorb", &worker_id, "--into", &taker_id]);

    assert_eq!(absorbed["worktrees"][0]["access"], "write");
    let log = fixture.run(&["log", &taker_id, "--json"]);
    let printed = String::from_utf8_lossy(&log.stdout);
    assert!(
        log.status.success() && printed.contains("\"absorbed_space\""),
        "{printed}"
    );
    wait_removed(&fixture, "worker");
    assert_eq!(git(&taker_path, &["rev-parse", "HEAD"]), feature);
    assert!(worker_path.join("later").exists(), "its worktree stays");
    let accesses = &fixture.space(&taker_id)["accesses"];
    assert_eq!(accesses.as_array().map(Vec::len), Some(2), "{accesses}");
}

#[test]
fn dirty_workspace_is_retained_and_failed_creation_can_be_removed() {
    let fixture = Fixture::new();
    let workspace = fixture.add("dirty");
    let file = Path::new(workspace["path"].as_str().unwrap()).join("untracked");
    fs::write(&file, "keep me").unwrap();
    assert!(
        !fixture
            .run(&["rm", "--wait", &fixture.id("dirty")])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "keep me");
    assert_eq!(fixture.space(&fixture.id("dirty"))["state"], "ready");
    fixture.ok(&["rm", "--wait", &fixture.id("dirty"), "--yes"]);
    assert!(!Path::new(workspace["path"].as_str().unwrap()).exists());
    fixture.start_failing("broken");
    fixture.ok(&["rm", "--wait", &fixture.id("broken")]);
}

#[test]
fn removal_keeps_an_unpushed_branch_without_asking_and_ignores_external_processes() {
    let fixture = Fixture::new();
    let workspace = fixture.add("unpushed");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join("tracked"), "different contents").unwrap();
    git(path, &["add", "tracked"]);
    git_with_identity(path, &["commit", "--allow-empty", "-m", "unpushed"]);
    assert_eq!(
        fixture.ok(&["rm", "--wait", &fixture.id("unpushed")])["branch_deleted"],
        false
    );
    git(
        &fixture.repo,
        &[
            "rev-parse",
            "--verify",
            workspace["branch"].as_str().unwrap(),
        ],
    );

    let workspace = fixture.add("external");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let mut process = Command::new("sleep")
        .arg("10")
        .current_dir(path)
        .spawn()
        .unwrap();
    let output = fixture.run(&["rm", "--wait", &fixture.id("external")]);
    let _ = process.kill();
    let _ = process.wait();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!path.exists());
}

#[test]
fn kept_branches_are_listed_and_deleted_on_request() {
    let fixture = Fixture::new();
    for name in ["first", "second", "third"] {
        let workspace = fixture.add(name);
        commit_file(Path::new(workspace["path"].as_str().unwrap()), name, name);
        assert_eq!(
            fixture.ok(&["rm", "--wait", &fixture.id(name)])["branch_deleted"],
            false
        );
    }
    let idle = fixture.add("idle");
    let names = |report: &Value| -> Vec<String> {
        report["branches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|branch| branch["branch"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        names(&fixture.ok(&["cleanup", "branches", "--dry-run"])),
        ["first", "second", "third"]
    );
    let branch_exists = |name: &str| {
        !git(&fixture.repo, &["branch", "--list", name])
            .trim()
            .is_empty()
    };

    let inferred = fixture.repo.file_name().unwrap().to_str().unwrap();
    assert_eq!(
        names(&fixture.ok(&["cleanup", "branches", "--dry-run", "--repo", inferred])),
        ["first", "second", "third"]
    );
    assert_eq!(
        names(&fixture.ok(&["cleanup", "branches", "second", "--dry-run"])),
        ["second"]
    );
    assert!(
        !fixture
            .run(&["cleanup", "branches", "missing", "--dry-run"])
            .status
            .success()
    );
    assert!(
        !fixture
            .run(&["cleanup", "branches", "first"])
            .status
            .success()
    );
    assert!(
        !fixture
            .run(&["cleanup", "branches", "missing", "--yes"])
            .status
            .success()
    );
    assert!(branch_exists("first"));

    let picker = fixture.root.path().join("bin/fzf");
    install_test_script(
        &picker,
        "#!/bin/sh\nawk -F '\\t' '$2 ~ /(first|second) |space      idle/'\n",
    );
    let (output, transcript) = fixture.interactive(&["cleanup"], "y\n");
    assert!(output.status.success(), "{transcript}");
    assert!(transcript.contains("1 unpushed commit"), "{transcript}");
    assert!(!branch_exists("first") && !branch_exists("second"));
    assert!(branch_exists("third"));
    assert!(!Path::new(idle["path"].as_str().unwrap()).exists());

    let deleted = fixture.ok(&["cleanup", "branches", "--all", "--yes"]);
    assert_eq!(names(&deleted), ["third"]);
    assert!(!branch_exists("third"));
    assert!(names(&fixture.ok(&["cleanup", "branches", "--dry-run"])).is_empty());
}

#[test]
fn branch_removal_deletes_branches_main_or_a_remote_has() {
    let fixture = Fixture::new();
    let commit = |path: &Path| {
        git(path, &["add", "."]);
        git_with_identity(path, &["commit", "--allow-empty", "-m", "work"]);
    };
    let same = fixture.add("same-tree");
    commit(Path::new(same["path"].as_str().unwrap()));
    assert_eq!(
        fixture.ok(&["rm", "--wait", &fixture.id("same-tree")])["branch_deleted"],
        true
    );

    let pushed = fixture.add("pushed");
    let path = Path::new(pushed["path"].as_str().unwrap());
    fs::write(path.join("tracked"), "different from main").unwrap();
    commit(path);
    git(
        &fixture.repo,
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/project.git",
        ],
    );
    git(path, &["update-ref", "refs/remotes/origin/pushed", "HEAD"]);
    git(path, &["branch", "--set-upstream-to=origin/pushed"]);
    git(
        &fixture.repo,
        &["update-ref", "refs/remotes/origin/main", "main"],
    );
    git(
        &fixture.repo,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    assert_eq!(
        fixture.ok(&["rm", "--wait", &fixture.id("pushed")])["branch_deleted"],
        true
    );

    let divergent = fixture.started(&[
        fixture.repo.to_str().unwrap(),
        "--branch",
        "divergent",
        "--base",
        "HEAD",
    ]);
    let path = Path::new(divergent["path"].as_str().unwrap());
    fs::write(path.join("tracked"), "unmerged work").unwrap();
    commit(path);
    assert_eq!(
        fixture.ok(&["rm", "--wait", &fixture.id("divergent")])["branch_deleted"],
        false
    );
    assert!(!path.exists());
}

#[test]
fn a_parent_removes_its_child_and_creates_it_again() {
    let fixture = Fixture::new();
    fixture.add("parent");
    fixture.add("other");
    let split = scoped_command(
        &fixture,
        "parent",
        &support::fixture::stub_start(&["--branch", "child"]),
    );
    assert!(split.status.success(), "{}", printed(&split));
    for name in ["parent", "other"] {
        let output = scoped_command(
            &fixture,
            "parent",
            &["rm", "--wait", &fixture.id(name), "--yes"],
        );
        assert!(!output.status.success(), "{name}: {}", printed(&output));
    }
    let held = scoped_command(
        &fixture,
        "parent",
        &support::fixture::stub_start(&["--branch", "held"]),
    );
    assert!(held.status.success(), "{}", printed(&held));
    fixture.ok(&[
        "acquire",
        "hold",
        "--space",
        &fixture.id("held"),
        "--name",
        "review",
    ]);
    let refused = scoped_command(
        &fixture,
        "parent",
        &[
            "rm",
            "--wait",
            &fixture.id("child"),
            &fixture.id("held"),
            "--yes",
        ],
    );
    assert!(!refused.status.success(), "{}", printed(&refused));
    assert_eq!(fixture.space(&fixture.id("child"))["state"], "ready");
    let removed = scoped_command(
        &fixture,
        "parent",
        &["rm", "--wait", &fixture.id("child"), "--yes"],
    );
    assert!(removed.status.success(), "{}", printed(&removed));
    let again = scoped_command(
        &fixture,
        "parent",
        &support::fixture::stub_start(&["--branch", "child"]),
    );
    assert!(again.status.success(), "{}", printed(&again));
    assert_eq!(
        fixture.space(&fixture.id("child"))["parent"]["name"],
        "parent"
    );
    assert_eq!(fixture.space(&fixture.id("other"))["name"], "other");
}

#[test]
fn removal_confirmation_says_when_the_checkpoint_cannot_keep_the_files() {
    let fixture = Fixture::new();
    let workspace = fixture.add("nested");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join("uncommitted"), "kept only by the worktree").unwrap();
    git(path, &["init", "-q", "nested"]);
    let (no, prompt) = fixture.interactive(&["rm", "--wait", &fixture.id("nested")], "n\n");
    assert!(!no.status.success());
    assert!(prompt.contains("cannot be restored"), "{prompt}");
    assert!(path.join("uncommitted").exists());
}

#[test]
fn interactive_removal_confirms_and_defaults_to_no_without_affecting_scripts() {
    let fixture = Fixture::new();
    fixture.ok(&["repo", "rename", fixture.repo.to_str().unwrap(), "project"]);
    let workspace = fixture.add("worker");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join("uncommitted"), "keep until approved").unwrap();
    let piped = fixture.run(&["rm", "--wait", &fixture.id("worker")]);
    assert!(!piped.status.success());
    let (no, prompt) = fixture.interactive(&["rm", "--wait", &fixture.id("worker")], "n\n");
    assert!(!no.status.success());
    assert!(!prompt.contains("cannot be restored"), "{prompt}");
    assert!(path.join("uncommitted").exists());
    let (yes, prompt) = fixture.interactive(&["rm", "--wait", &fixture.id("worker")], "maybe\ny\n");
    assert!(yes.status.success(), "{prompt}");
    assert!(!path.exists());
    let branch_exists = git(
        &fixture.repo,
        &["branch", "--list", workspace["branch"].as_str().unwrap()],
    );
    assert!(branch_exists.trim().is_empty());
    for answer in ["n\n", "\n", "\x04"] {
        let (no, prompt) = fixture.interactive(&["repo", "rm", "project"], answer);
        assert!(!no.status.success(), "{prompt}");
        assert!(fixture.repo.exists());
    }
    let (json, _) = fixture.interactive(&["--json", "repo", "rm", "project"], "y\n");
    assert!(!json.status.success());
    assert!(fixture.repo.exists());
    let (yes, prompt) = fixture.interactive(&["repo", "rm", "project"], "Y\n");
    assert!(yes.status.success(), "{prompt}");
    assert!(!fixture.repo.exists());
}

#[test]
fn removal_of_several_workspaces_confirms_once_and_checks_all_first() {
    let fixture = Fixture::new();
    let names = ["first", "second", "third"];
    let workspaces: Vec<Value> = names.iter().map(|name| fixture.add(name)).collect();
    let path = |index: usize| PathBuf::from(workspaces[index]["path"].as_str().unwrap());
    for index in [0, 2] {
        fs::write(path(index).join("uncommitted"), "unsaved").unwrap();
    }
    let refused = fixture.run(&[
        "rm",
        "--wait",
        &fixture.id("first"),
        &fixture.id("missing"),
        "--yes",
    ]);
    assert!(!refused.status.success());
    assert!(path(0).exists());
    let state = fixture
        .root
        .path()
        .join("state/workspaces")
        .join(workspaces[1]["id"].as_str().unwrap());
    fs::create_dir_all(&state).unwrap();
    fs::write(state.join("closing-herdr-w1:p7"), "").unwrap();
    let refused = fixture
        .command()
        .args([
            "rm",
            "--wait",
            &fixture.id("first"),
            &fixture.id("second"),
            "--yes",
        ])
        .env("HERDR_ENV", "1")
        .env("HERDR_PANE_ID", "w1:p7")
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(path(0).exists());
    fs::remove_file(state.join("closing-herdr-w1:p7")).unwrap();

    let (no, prompt) = fixture.interactive(
        &[
            "rm",
            "--wait",
            &fixture.id("first"),
            &fixture.id("second"),
            &fixture.id("third"),
        ],
        "n\n",
    );
    let prompt = prompt.replace("\r\n", "\n");
    assert!(!no.status.success(), "{prompt}");
    assert_eq!(prompt.matches("Are you sure? [y/N]").count(), 1, "{prompt}");
    assert!(prompt.contains("first:\n  Deletes: "), "{prompt}");
    assert!(prompt.contains("third:\n  Deletes: "), "{prompt}");
    assert!(!prompt.contains("second:"), "{prompt}");
    assert!((0..3).all(|index| path(index).exists()));

    let (picked, prompt) = fixture.pick(
        &["rm", "--wait"],
        &format!(
            "{} {}",
            workspaces[0]["id"].as_str().unwrap(),
            workspaces[1]["id"].as_str().unwrap()
        ),
        "y\n",
    );
    assert!(picked.status.success(), "{prompt}");
    assert!(!path(0).exists() && !path(1).exists() && path(2).exists());

    let second = fixture.add("fourth");
    let third = workspaces[2]["id"].as_str().unwrap();
    let removed = fixture.ok(&[
        "rm",
        "--wait",
        &fixture.id("third"),
        third,
        &fixture.id("fourth"),
        "--yes",
    ]);
    let removed_names: Vec<&str> = removed["removed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|removal| removal["space"].as_str().unwrap())
        .collect();
    assert_eq!(removed_names, ["third", "fourth"]);
    assert_eq!(removed["failed"], serde_json::json!([]));
    assert!(!path(2).exists());
    assert!(!Path::new(second["path"].as_str().unwrap()).exists());
}

#[test]
fn removal_confirmation_lists_git_changes_before_asking() {
    let fixture = Fixture::new();
    let workspace = fixture.add("preview");
    let path = Path::new(workspace["path"].as_str().unwrap());
    for name in ["modified", "deleted"] {
        fs::write(path.join(name), "original\n").unwrap();
    }
    git(path, &["add", "."]);
    git_with_identity(path, &["commit", "-m", "Files for removal preview"]);
    git(path, &["mv", "tracked", "renamed file"]);
    fs::write(path.join("modified"), "changed\n").unwrap();
    fs::remove_file(path.join("deleted")).unwrap();
    fs::write(path.join("added"), "staged\n").unwrap();
    git(path, &["add", "added"]);
    fs::create_dir(path.join("new directory")).unwrap();
    fs::write(path.join("new directory/child"), "untracked\n").unwrap();
    fs::write(path.join("line\nbreak"), "untracked\n").unwrap();
    fs::create_dir(path.join("ignored")).unwrap();
    fs::write(path.join("ignored/cache"), "ignored\n").unwrap();
    git(path, &["config", "status.relativePaths", "true"]);
    git(path, &["config", "status.showUntrackedFiles", "no"]);

    let (no, prompt) = fixture.interactive(&["rm", "--wait", &fixture.id("preview")], "n\n");
    assert!(!no.status.success(), "{prompt}");
    let confirmation = prompt.find("Are you sure? [y/N]").unwrap();
    for entry in [
        "A  added",
        " D deleted",
        " M modified",
        "R  tracked -> \"renamed file\"",
        "?? \"new directory/child\"",
        "?? \"line\\nbreak\"",
    ] {
        let position = prompt.find(entry).unwrap_or_else(|| panic!("{prompt}"));
        assert!(position < confirmation, "{prompt}");
    }
    assert!(!prompt.contains("ignored/cache"), "{prompt}");
    assert_eq!(
        fs::read_to_string(path.join("modified")).unwrap(),
        "changed\n"
    );
    assert!(path.join("new directory/child").exists());
    let removed = fixture.run(&["rm", "--wait", &fixture.id("preview"), "--yes"]);
    assert!(removed.status.success());
    assert!(!path.exists());
}

#[test]
fn removal_preview_limits_large_untracked_directories() {
    let fixture = Fixture::new();
    let workspace = fixture.add("large-preview");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::create_dir(path.join("untracked")).unwrap();
    for index in 0..500 {
        fs::write(
            path.join(format!("untracked/{index:03}-{}", "x".repeat(140))),
            "keep until approved",
        )
        .unwrap();
    }
    let (no, prompt) = fixture.interactive(&["rm", "--wait", &fixture.id("large-preview")], "n\n");
    assert!(!no.status.success(), "{prompt}");
    assert_eq!(prompt.matches("?? untracked/").count(), 50, "{prompt}");
    assert!(prompt.contains("450 more"), "{prompt}");
    assert_eq!(fs::read_dir(path.join("untracked")).unwrap().count(), 500);
    let piped = fixture.run(&["rm", "--wait", &fixture.id("large-preview")]);
    assert!(!piped.status.success());
    let error = String::from_utf8_lossy(&piped.stderr);
    assert!(!error.contains("?? untracked/"), "{error}");
    fixture.ok(&["rm", "--wait", &fixture.id("large-preview"), "--yes"]);
    assert!(!path.exists());
}

// Fail one Git operation while leaving fixture setup and verification on real Git.
fn install_failing_git(fixture: &Fixture) {
    let bin = fixture.root.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let real_git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file() && path.metadata().unwrap().permissions().mode() & 0o111 != 0)
        .unwrap()
        .canonicalize()
        .unwrap();
    // The macOS developer-tool shim resolves the tool by its invoked basename.
    let real_bin = bin.join("real");
    fs::create_dir(&real_bin).unwrap();
    std::os::unix::fs::symlink(real_git, real_bin.join("git")).unwrap();
    install_test_script(
        bin.join("git"),
        r#"#!/bin/sh
if [ -f "$HOME/git-failure" ]; then
    failure=$(cat "$HOME/git-failure")
    for arg; do
        if [ "$arg" = "$failure" ]; then
            echo "injected Git predicate failure" >&2
            exit 128
        fi
    done
fi
exec "$HOME/bin/real/git" "$@"
"#,
    );
}

#[test]
fn daemon_git_predicate_failures_preserve_branches_and_workspaces() {
    let fixture = Fixture::new();
    let worker = fixture.add("worker");
    let path = Path::new(worker["path"].as_str().unwrap());
    upstream_remote(&fixture);
    // Synced first, so the daemon's own syncs leave main where it is.
    fixture.ok(&["repo", "sync", fixture.repo.to_str().unwrap()]);
    // Make the default's tree differ so removal must check ancestry.
    fs::write(path.join("tracked"), "preserved work\n").unwrap();
    git(path, &["add", "tracked"]);
    git_with_identity(path, &["commit", "-m", "work"]);
    let before = git(&fixture.repo, &["rev-parse", "main"]);
    install_failing_git(&fixture);
    for (failure, args) in [
        ("--is-ancestor", vec!["merge", "-s", &fixture.id("worker")]),
        (
            "--is-ancestor",
            vec!["rm", "--wait", &fixture.id("worker"), "--yes"],
        ),
    ] {
        fs::write(fixture.root.path().join("git-failure"), failure).unwrap();
        let output = fixture.run(&args);
        assert!(!output.status.success(), "{args:?}: {}", printed(&output));
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("injected Git predicate failure"),
            "{args:?}: {error}"
        );
        assert!(!error.contains("diverged"), "{error}");
        assert_eq!(git(&fixture.repo, &["rev-parse", "main"]), before);
        assert!(path.is_dir());
        assert_eq!(
            fs::read_to_string(path.join("tracked")).unwrap(),
            "preserved work\n"
        );
        assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
    }
}

#[test]
fn holds_are_visible_and_manual_removal_confirms_holders() {
    let mut fixture = Fixture::new();
    let workspace = fixture.add("held");
    let hold = fixture.ok(&[
        "acquire",
        "hold",
        "--space",
        &fixture.id("held"),
        "--name",
        "app-thread",
        "--reason",
        "Open thread",
    ]);
    assert_eq!(hold["space_id"], workspace["id"]);
    let expected = serde_json::json!([hold]);
    assert_eq!(fixture.space(&fixture.id("held"))["holds"], expected);
    assert_eq!(fixture.ok(&["list"])[0]["holds"], expected);
    assert_eq!(
        fixture.ok(&["leases", "hold", "--space", &fixture.id("held")]),
        expected
    );
    let empty = fixture.run(&["release", "--space", &fixture.id("held")]);
    assert!(!empty.status.success(), "{}", printed(&empty));
    assert_eq!(
        fixture.ok(&["leases", "hold", "--space", &fixture.id("held")]),
        expected
    );
    assert_eq!(
        fixture.ok(&["leases", "hold", "--all"])[0]["holds"],
        expected
    );
    let held_id = fixture.id("held");
    let scoped = |args: &[&str]| {
        let mut command = vec![
            "run",
            "--workspace",
            &held_id,
            "--",
            support::shoal_binary(),
            "--json",
        ];
        command.extend_from_slice(args);
        fixture.run(&command)
    };
    let listed = scoped(&["leases", "hold"]);
    assert!(listed.status.success(), "{}", printed(&listed));
    assert_eq!(
        serde_json::from_slice::<Value>(&listed.stdout).unwrap(),
        expected
    );
    let unexplained = scoped(&["acquire", "hold", "--name", "scoped"]);
    assert!(!unexplained.status.success());
    let requested = scoped(&[
        "acquire",
        "hold",
        "--name",
        "scoped",
        "--reason",
        "Keep my notes",
    ]);
    assert_eq!(requested.status.code(), Some(2), "{}", printed(&requested));
    assert!(
        format!("{}", printed(&requested)).contains("approval_pending"),
        "{}",
        printed(&requested)
    );
    let release = scoped(&["release", "hold", "--name", "app-thread"]);
    assert!(!release.status.success());
    fixture.restart();
    assert_eq!(
        fixture.ok(&["leases", "hold", "--space", &fixture.id("held")]),
        expected
    );
    let (no, prompt) = fixture.interactive(&["rm", "--wait", &fixture.id("held")], "n\n");
    assert!(!no.status.success());
    assert!(prompt.contains("app-thread"), "{prompt}");
    let removed = fixture.ok(&["rm", "--wait", &fixture.id("held"), "--yes"]);
    assert_eq!(removed["holds"], expected);
    let missing = fixture.add("missing-held");
    commit_file(
        Path::new(missing["path"].as_str().unwrap()),
        "missing-held",
        "work",
    );
    fixture.ok(&[
        "acquire",
        "hold",
        "--space",
        &fixture.id("missing-held"),
        "--name",
        "app",
    ]);
    fs::remove_dir_all(missing["path"].as_str().unwrap()).unwrap();
    fixture.restart();
    wait_removed(&fixture, "missing-held");
    assert!(!git(&fixture.repo, &["branch", "--list", "missing-held"]).is_empty());
}

#[test]
fn removing_a_parent_lists_and_removes_its_children() {
    let fixture = Fixture::new();
    fixture.add("parent");
    let child = fixture.started(&["--branch", "child", "--parent", &fixture.id("parent")]);
    let child_path = Path::new(child["path"].as_str().unwrap()).to_owned();
    let piped = fixture.run(&["rm", "--wait", &fixture.id("parent")]);
    assert!(!piped.status.success());
    let (no, prompt) = fixture.interactive(&["rm", "--wait", &fixture.id("parent")], "n\n");
    assert!(!no.status.success());
    assert!(prompt.contains("child"), "{prompt}");
    assert!(child_path.exists());
    let (yes, prompt) = fixture.interactive(&["rm", "--wait", &fixture.id("parent")], "y\n");
    assert!(yes.status.success(), "{prompt}");
    assert!(!child_path.exists());
    assert!(
        !fixture
            .run(&["status", &fixture.id("child")])
            .status
            .success()
    );

    fixture.add("parent");
    fixture.started(&["--branch", "child", "--parent", &fixture.id("parent")]);
    let removed = fixture.ok(&["rm", "--wait", &fixture.id("parent"), "--yes"]);
    assert_eq!(
        removed["children"],
        serde_json::json!(["child"]),
        "{removed}"
    );
}

#[test]
fn a_named_child_its_failed_parent_took_is_not_removed_again() {
    let fixture = Fixture::with_config(Some("hooks.pre_remove = 'hook.sh'\n"));
    install_hook_script(
        fixture.repo.join("hook.sh"),
        "test \"$SHOAL_WORKSPACE\" != parent\n",
    );
    commit_resource_config(&fixture.repo, "");
    fixture.add("parent");
    let parent = fixture.id("parent");
    let child = fixture.started(&["--branch", "child", "--parent", &parent]);
    let child_id = child["id"].as_str().unwrap();
    let output = fixture.run(&["--json", "rm", "--wait", child_id, &parent, "--yes"]);
    assert!(!output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let failed: Vec<_> = report["failed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["workspace"])
        .collect();
    assert_eq!(failed, ["parent"], "{report}");
    assert!(!Path::new(child["path"].as_str().unwrap()).exists());
}

#[test]
fn a_disposable_workspace_goes_whatever_it_holds_without_a_checkpoint() {
    let fixture = Fixture::new();
    let repo = fixture.repo.to_str().unwrap();
    let workspace = fixture.started(&[repo, "--branch", "scratch", "--disposable"]);
    assert_eq!(workspace["disposable"], true);
    let path = PathBuf::from(workspace["path"].as_str().unwrap());
    fs::write(path.join("tracked"), "changed\n").unwrap();
    git_with_identity(&path, &["commit", "-qam", "unpushed"]);
    fs::write(path.join("untracked"), "draft\n").unwrap();
    let child = fixture.started(&[
        "--mode",
        "audit",
        "--parent",
        &fixture.id("scratch"),
        "--disposable",
    ]);
    let child_path = PathBuf::from(child["path"].as_str().unwrap());
    fs::write(child_path.join("untracked"), "draft\n").unwrap();

    let removed = fixture.ok(&["rm", "--wait", &fixture.id("scratch")]);
    assert_eq!(removed["branch_deleted"], true, "{removed}");
    assert!(!path.exists() && !child_path.exists());
    assert!(git(&fixture.repo, &["branch", "--list", "scratch"]).is_empty());
    assert_eq!(
        fixture.ok(&["restore"])["removed"].clone(),
        serde_json::json!([])
    );

    fixture.add("kept");
    fixture.started(&[repo, "--branch", "scratch-2", "--disposable"]);
    let directory = fixture.root.path().join("exports");
    let refused = fixture.run(&[
        "move",
        "--repo",
        repo,
        "--all",
        "-o",
        directory.to_str().unwrap(),
        "--yes",
    ]);
    assert!(!refused.status.success());
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 2);
}

#[test]
fn removing_a_parent_does_not_skip_another_target_its_child_shares_a_name_with() {
    let fixture = Fixture::new();
    fixture.add("parent");
    let child = fixture.started(&["--branch", "child", "--parent", &fixture.id("parent")]);
    let other = fixture.add("other");
    let (child, other) = (child["id"].as_str().unwrap(), other["id"].as_str().unwrap());
    for id in [child, other] {
        fixture.ok(&["set", id, "--name", "Same"]);
    }
    let parent = fixture.id("parent");

    fixture.ok(&["rm", "--wait", &parent, other, "--yes"]);

    let left = fixture.ok(&["list"]);
    assert_eq!(left.as_array().unwrap().len(), 0, "{left}");
}

#[test]
fn removal_releases_only_the_direct_wait_the_user_accepts() {
    let fixture = Fixture::new();
    for name in ["api", "data", "ui", "docs"] {
        fixture.add(name);
    }
    let api = fixture.id("api");
    let data = fixture.id("data");
    let ui = fixture.id("ui");
    let docs = fixture.id("docs");
    for (space, target) in [(&ui, &api), (&ui, &data), (&docs, &ui)] {
        fixture.ok(&[
            "set",
            space,
            "--add-blocker",
            target,
            "--reason",
            "needs work",
        ]);
    }
    for (target, answer) in [(&api, "\n"), (&data, "y\n")] {
        let (output, transcript) = fixture.interactive(&["rm", target, "--wait"], answer);
        assert!(output.status.success(), "{} {transcript}", printed(&output));
        assert!(transcript.contains("(ui) waits for"), "{transcript}");
        assert!(!transcript.contains("(docs)"), "{transcript}");
    }
    for (space, target) in [(&ui, &api), (&docs, &ui)] {
        let progress = fixture.ok(&["progress", "--space", space]);
        let blockers = progress["blockers"].as_array().unwrap();
        assert_eq!(blockers.len(), 1, "{progress}");
        assert_eq!(blockers[0]["target"], target.as_str(), "{progress}");
    }
}

fn seeded_outputs(policy: &str) -> Fixture {
    let config = format!("[permissions]\nadmin = '{policy}'\ncontrol_any_space = '{policy}'\n");
    let mut fixture = Fixture::with_config(Some(&config));
    install_test_script(
        fixture.repo.join("seed.sh"),
        "#!/bin/sh\nmkdir -p out/seed\n",
    );
    git(&fixture.repo, &["add", "seed.sh"]);
    let seed = "setup.caches = ['out']\n\
                [caches.out]\naccess = 'copy'\nwarm = ['./seed.sh']\npaths = ['out']\n";
    commit_file(&fixture.repo, ".shoal.toml", seed);
    // The daemon refreshes every repository's seed as it starts.
    fixture.restart();
    let listed = fixture.ok(&["repo", "ls"]);
    let workspaces = listed[0]["workspaces_dir"].as_str().unwrap().to_owned();
    let snapshot = Path::new(&workspaces).join(".seed/caches/out/snapshot");
    wait_until("the seed build", || snapshot.is_dir());
    for name in ["agent", "outside"] {
        let path = PathBuf::from(fixture.add(name)["path"].as_str().unwrap());
        assert!(path.join("out/seed").is_dir(), "{}", path.display());
        fs::write(path.join("out/extra"), "built since the seed").unwrap();
    }
    fixture
}

/// Run `shoal --json <args>` in `workspace` with its exported scope, as an
/// agent's tool call does, outside any `shoal run`, which keeps outputs.
fn as_agent(fixture: &Fixture, workspace: &str, args: &[&str]) -> Output {
    let exported = fixture.ok(&["internal", "env", &fixture.id(workspace)]);
    let env: std::collections::BTreeMap<String, String> = serde_json::from_value(exported).unwrap();
    fixture
        .command()
        .envs(&env)
        .arg("--json")
        .args(args)
        .output()
        .unwrap()
}

fn extra_output(fixture: &Fixture, workspace: &str) -> PathBuf {
    let space = fixture.space(&fixture.id(workspace));
    Path::new(space["path"].as_str().unwrap()).join("out/extra")
}

fn assert_no_approvals(fixture: &Fixture) {
    let requests = fixture.ok(&["approvals"]);
    assert_eq!(requests, serde_json::json!([]));
}

#[test]
fn an_agent_proposing_admin_resets_its_own_outputs_without_approval() {
    let fixture = seeded_outputs("propose");
    let own = fixture.id("agent");
    let extra = extra_output(&fixture, "agent");
    let reset = |args: &[&str]| {
        let output = as_agent(&fixture, "agent", args);
        assert!(output.status.success(), "{}", printed(&output));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let preview = reset(&["cleanup", "outputs", &own, "--dry-run"]);
    assert!(
        preview["outputs"][0]["outcome"]["reset"].is_object(),
        "{preview}"
    );
    assert!(extra.exists());
    let report = reset(&["cleanup", "outputs", &own]);
    assert!(
        report["outputs"][0]["outcome"]["reset"].is_object(),
        "{report}"
    );
    assert!(!extra.exists());
    assert_no_approvals(&fixture);

    // Without a name, the reset considers only the space it controls, whose
    // small output has too little to gain; named, the other space waits for
    // control.
    let outside = extra_output(&fixture, "outside");
    let unnamed = reset(&["cleanup", "outputs", "--dry-run"]);
    let considered: Vec<_> = (unnamed["outputs"].as_array().unwrap().iter())
        .map(|output| output["id"].as_str().unwrap())
        .collect();
    assert_eq!(considered, [own.as_str()], "{unnamed}");
    let named = as_agent(
        &fixture,
        "agent",
        &["cleanup", "outputs", &fixture.id("outside")],
    );
    let pending = super::approvals::pending_approval(named);
    assert_eq!(pending["target"], "action/control_any_space", "{pending}");
    assert!(outside.exists());
}

#[test]
fn an_agent_denied_admin_resets_its_own_outputs() {
    let fixture = seeded_outputs("deny");
    let extra = extra_output(&fixture, "agent");
    let output = as_agent(
        &fixture,
        "agent",
        &["cleanup", "outputs", &fixture.id("agent")],
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(!extra.exists());
    let outside = extra_output(&fixture, "outside");
    let named = as_agent(
        &fixture,
        "agent",
        &["cleanup", "outputs", &fixture.id("outside")],
    );
    assert!(!named.status.success(), "{}", printed(&named));
    assert_ne!(named.status.code(), Some(2), "{}", printed(&named));
    assert!(outside.exists());
    assert_no_approvals(&fixture);
}
