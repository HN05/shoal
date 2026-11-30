//! Starting agents: `shoal start` and its modes, agent launches, trust,
//! permissions, forks, the agent queue and desktop apps.
use super::chats::{
    chat_args, chat_session_fixture, install_recording_agent, journal, save_running_chat,
};
use super::forge::{forge_origin, forgejo_pull, github_issue, install_api_curl, script_api};
use super::zmx::{created_zmx_session, wait_zmx_sessions_ended, zmx_calls};
use super::*;

#[test]
fn a_scoped_start_refuses_a_detached_agent_without_zmx_before_creating_the_child() {
    let fixture =
        Fixture::with_config(Some("[agents.droid]\ncommand = ['fake-droid', '{args}']\n"));
    let bin = fixture.root.path().join("bin");
    install_test_script_with_mode(bin.join("fake-droid"), "#!/bin/sh\nexit 0\n", 0o700);
    fixture.add("parent");
    // Outside Herdr the daemon starts the parent agent's child agent in a
    // detached zmx session.
    let output = fixture
        .command()
        .args([
            "run",
            "--workspace",
            &fixture.id("parent"),
            "--",
            support::shoal_binary(),
            "start",
            "--wait",
            fixture.repo.to_str().unwrap(),
            "--branch",
            "child",
            "--agent",
            "droid",
        ])
        .env(
            "PATH",
            format!("{}:{}", bin.display(), fixture.system_path()),
        )
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
}

#[test]
fn start_refuses_an_unavailable_agent_before_creating_the_child() {
    let fixture = Fixture::new();
    fixture.add("parent");
    let output = fixture.run(&[
        "start",
        "--wait",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "child",
        "--parent",
        &fixture.id("parent"),
        "--agent",
        "droid",
    ]);
    assert!(!output.status.success());
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
}

#[test]
fn start_refuses_a_fork_without_a_running_parent_agent_before_creating_the_child() {
    let fixture = Fixture::new();
    fixture.add("parent");
    let repo = fixture.repo.to_str().unwrap();
    let output = fixture.run(&[
        "start",
        "--wait",
        repo,
        "--branch",
        "child",
        "--parent",
        &fixture.id("parent"),
        "--fork",
    ]);
    assert!(!output.status.success());
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
}

/// The parent's agent starts a child whose agent starts from a fork of its
/// session, prompted with the arguments after `--`.
#[test]
fn start_runs_the_childs_agent_from_a_fork_of_the_parents_session() {
    let fixture = Fixture::with_config(Some(
        "[machine.overload.disk]\nenabled = false\n[agents.claude]\ncommand = ['sh', '-c', 'exec sh \"$HOME/agent.sh\" \"$@\"', 'claude']\n",
    ));
    // The daemon's worker starts the child's agent in a detached session.
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    // The parent reports its session as Claude Code's hooks do and splits
    // the child; the forked agent records its arguments.
    fs::write(
        fixture.root.path().join("agent.sh"),
        format!(
            "if [ \"$1\" = --resume ]; then printf '%s\\0' \"$@\" > \"$HOME/forked.tmp\"; mv \"$HOME/forked.tmp\" \"$HOME/forked\"; exit 0; fi\n\
             printf '{{\"session_id\":\"parent-session\"}}' | '{shoal}' internal agent-state idle >/dev/null || exit 3\n\
             '{shoal}' --json start \"$(cat \"$HOME/repo-path\")\" --branch refused --fork --agent pi 2> \"$HOME/refused.err\"\n\
             '{shoal}' --json start \"$(cat \"$HOME/repo-path\")\" --branch child --fork -- 'Take the child part' > \"$HOME/split.json\" 2> \"$HOME/split.err\"\n",
            shoal = support::shoal_binary(),
        ),
    )
    .unwrap();
    fs::write(
        fixture.root.path().join("repo-path"),
        fixture.repo.to_str().unwrap(),
    )
    .unwrap();
    fixture.add("parent");
    let output = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("parent"),
            "--here",
            "--agent",
            "claude",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let home = fixture.root.path();
    // It reports the child, then the agent queued there.
    let started = fs::read_to_string(home.join("split.json")).unwrap();
    let queued: Value = serde_json::from_str(started.lines().last().unwrap_or_default())
        .unwrap_or_else(|error| {
            panic!(
                "{error}: {started}{}",
                fs::read_to_string(home.join("split.err")).unwrap()
            )
        });
    assert_eq!(queued["agent"], "claude", "{queued}");
    // An agent that cannot start from a fork is refused before its
    // workspace is created.
    let refused = fs::read_to_string(home.join("refused.err")).unwrap();
    assert!(refused.contains("cannot fork a session of pi"), "{refused}");
    let names = fixture.ok(&["list"]).to_string();
    assert!(!names.contains("\"refused\""), "{names}");
    assert_forked(&fixture, "Take the child part");
}

/// A chat's agent starts a workspace below the chat whose agent starts from
/// a fork of the chat agent's session.
#[test]
fn start_runs_the_childs_agent_from_a_fork_of_the_parent_chats_session() {
    let fixture = Fixture::with_config(Some(
        "[machine.overload.disk]\nenabled = false\n[agents.claude]\ncommand = ['sh', '-c', 'exec sh \"$HOME/agent.sh\" \"$@\"', 'claude']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    fs::write(
        fixture.root.path().join("agent.sh"),
        format!(
            "if [ \"$1\" = --resume ]; then printf '%s\\0' \"$@\" > \"$HOME/forked.tmp\"; mv \"$HOME/forked.tmp\" \"$HOME/forked\"; exit 0; fi\n\
             printf '{{\"session_id\":\"parent-session\"}}' | '{shoal}' internal agent-state idle >/dev/null || exit 3\n\
             '{shoal}' --json start \"$(cat \"$HOME/repo-path\")\" --branch child --fork -- 'Build the plan' > \"$HOME/split.json\" 2> \"$HOME/split.err\"\n",
            shoal = support::shoal_binary(),
        ),
    )
    .unwrap();
    fs::write(
        fixture.root.path().join("repo-path"),
        fixture.repo.to_str().unwrap(),
    )
    .unwrap();
    let (output, transcript) = fixture.interactive_command(
        fixture.command().current_dir(&fixture.repo).args([
            "start", "--mode", "chat", "--here", "--agent", "claude", "--name", "plan",
        ]),
        "",
    );
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    let home = fixture.root.path();
    let started = fs::read_to_string(home.join("split.json")).unwrap();
    let queued: Value = serde_json::from_str(started.lines().last().unwrap_or_default())
        .unwrap_or_else(|error| {
            panic!(
                "{error}: {started}{}",
                fs::read_to_string(home.join("split.err")).unwrap()
            )
        });
    assert_eq!(queued["agent"], "claude", "{queued}");
    let child = fixture.ok(&["status", &fixture.id("child")]);
    assert_eq!(child["workspace"]["parent"]["name"], "plan", "{child}");
    assert_forked(&fixture, "Build the plan");
}

/// Wait for the forked agent of a fork test's child to start, and check it
/// resumed a fork of the parent's session with `task`.
fn assert_forked(fixture: &Fixture, task: &str) {
    let forked = fixture.root.path().join("forked");
    wait_until("the forked agent start", || forked.exists());
    let args = fs::read_to_string(&forked).unwrap();
    let args: Vec<_> = args.trim_end_matches('\0').split('\0').collect();
    assert_eq!(
        args[..3],
        ["--resume", "parent-session", "--fork-session"],
        "{args:?}"
    );
    assert_eq!(args.last(), Some(&task), "{args:?}");
}

/// An agent starts a copy of its own workspace, whose agent starts from a
/// fork of its session and works on the same files.
#[test]
fn start_runs_a_copys_agent_from_a_fork_of_the_copied_workspaces_session() {
    let fixture = Fixture::with_config(Some(
        "[machine.overload.disk]\nenabled = false\n[agents.claude]\ncommand = ['sh', '-c', 'exec sh \"$HOME/agent.sh\" \"$@\"', 'claude']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    // The agent reports its session, leaves a change and copies its
    // workspace; the forked agent records its arguments.
    fs::write(
        fixture.root.path().join("agent.sh"),
        format!(
            "if [ \"$1\" = --resume ]; then printf '%s\\0' \"$@\" > \"$HOME/forked.tmp\"; mv \"$HOME/forked.tmp\" \"$HOME/forked\"; exit 0; fi\n\
             printf '{{\"session_id\":\"parent-session\"}}' | '{shoal}' internal agent-state idle >/dev/null || exit 3\n\
             echo 'half done' > untracked\n\
             '{shoal}' --json start --copy --fork -- 'Try another approach' > \"$HOME/copy.json\" 2> \"$HOME/copy.err\"\n",
            shoal = support::shoal_binary(),
        ),
    )
    .unwrap();
    fixture.add("parent");
    let output = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("parent"),
            "--here",
            "--agent",
            "claude",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let home = fixture.root.path();
    let errors = fs::read_to_string(home.join("copy.err")).unwrap();
    // Its preparation makes the copy once the start has recorded it.
    let status = || fixture.ok(&["status", &fixture.id("parent-copy")]);
    wait_until("the copy's preparation", || {
        status()["workspace"]["copied_from"].is_object()
    });
    let copy = &status()["workspace"];
    assert_eq!(copy["branch"], "parent-copy", "{copy} {errors}");
    assert_eq!(copy["copied_from"]["workspace"]["name"], "parent", "{copy}");
    let path = Path::new(copy["path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(path.join("untracked")).unwrap(),
        "half done\n"
    );
    let forked = home.join("forked");
    wait_until("the forked agent start", || forked.exists());
    let args = fs::read_to_string(&forked).unwrap();
    let args: Vec<_> = args.trim_end_matches('\0').split('\0').collect();
    assert_eq!(args[..2], ["--resume", "parent-session"], "{args:?}");
    assert_eq!(args.last(), Some(&"Try another approach"), "{args:?}");
}

/// A start without a terminal returns once its workspace is recorded, with
/// the entry of its agent, which waits while the preparation creates the
/// worktree and sets it up.
#[test]
fn a_detached_start_returns_once_its_workspace_is_recorded() {
    let config = "[machine.overload.disk]\nenabled = false\n[agents.waiter]\ncommand = ['sh', '-c', 'exit 0']\n";
    let fixture = Fixture::with_config(Some(config));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    // Setup waits for `go`, so the start cannot have waited for it.
    install_test_script(
        fixture.repo.join("setup.sh"),
        "#!/bin/sh\ni=0\nwhile [ ! -e go ]; do i=$((i+1)); [ $i -lt 600 ] || exit 4; sleep 0.1; done\n",
    );
    commit_resource_config(&fixture.repo, "setup.command = 'setup.sh'\n");
    let repo = fixture.repo.to_str().unwrap();
    let start = [
        "--json", "start", repo, "--branch", "child", "--agent", "waiter",
    ];
    let output = fixture.run(&start);
    assert!(output.status.success(), "{}", printed(&output));
    let values: Vec<Value> = serde_json::Deserializer::from_slice(&output.stdout)
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap();
    let [workspace, entry] = &values[..] else {
        panic!("expected the workspace, then the entry: {values:?}");
    };
    assert_eq!(workspace["state"], "preparing", "{workspace}");
    assert_eq!(workspace["checkout"]["state"], "pending", "{workspace}");
    assert_eq!(entry["state"], "queued", "{entry}");
    assert_eq!(
        entry["blockers"],
        serde_json::json!(["setup of child"]),
        "{entry}"
    );
    // The preparation goes on without the caller.
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    wait_until("the worktree", || path.join("setup.sh").exists());
    fs::write(path.join("go"), "").unwrap();
    let id = fixture.id("child");
    wait_until("the setup", || {
        fixture.ok(&["status", &id])["workspace"]["state"] == "ready"
    });
}

/// A scoped caller's `start --here` runs the new child's agent in its own
/// process, as the child's own agent with the child's scope, which a stop of
/// the caller leaves running though the start shares the caller's process
/// group.
#[test]
fn a_scoped_start_runs_its_agent_here_as_the_childs() {
    let config = "[agents.waiter]\ncommand = ['sh', '-c', '. \"$HOME/agent.sh\"']\n";
    let fixture = Fixture::with_config(Some(config));
    let agent = "echo \"$SHOAL_SPACE\" \"$SHOAL_SCOPE_TOKEN\" > \"$HOME/agent-env\"\n\
                 trap 'exit 0' TERM\n\
                 echo $$ > \"$HOME/agent-pid\"\n\
                 while :; do sleep 1; done\n";
    fs::write(fixture.root.path().join("agent.sh"), agent).unwrap();
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    fixture.add("parent");
    // The caller's shell leads its process group, which the start shares.
    let caller = "echo \"$SHOAL_SCOPE_TOKEN\" > \"$HOME/caller-token\"; \
                  \"$SHOAL\" --json start \"$REPO\" --branch child --here --agent waiter; :";
    let mut run = fixture.command();
    run.args([
        "run",
        "--workspace",
        &fixture.id("parent"),
        "--",
        "sh",
        "-c",
        caller,
    ])
    .env("SHOAL", support::shoal_binary())
    .env("REPO", &fixture.repo)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    let mut run = run.spawn().unwrap();
    let read = |name: &str| fs::read_to_string(fixture.root.path().join(name)).ok();
    let pid: u32 = wait_for("the child's agent", || {
        read("agent-pid")?.trim().parse().ok()
    });
    let child = &fixture.ok(&["status", &fixture.id("child")])["workspace"];
    assert_eq!(child["parent"]["id"], fixture.id("parent"), "{child}");
    let recorded = read("agent-env").unwrap();
    let [workspace, token] = recorded.split_whitespace().collect::<Vec<_>>()[..] else {
        panic!("{recorded:?}");
    };
    assert_eq!(workspace, fixture.id("child"));
    let caller_token = read("caller-token").unwrap();
    assert!(
        !token.is_empty() && token != caller_token.trim(),
        "{recorded:?}"
    );
    fixture.ok(&["stop", &fixture.id("parent"), "--skip-children"]);
    run.wait().unwrap();
    assert!(process_running(pid));
    fixture.ok(&["stop", &fixture.id("child")]);
}

/// A scoped caller's blocked start records its workspace below the caller
/// at once, with its agent queued there, and creates the worktree on the
/// blocker's branch once the blocker is done.
#[test]
fn a_scoped_start_records_a_blocked_workspace_at_once() {
    let fixture = Fixture::with_config(Some("[agents.waiter]\ncommand = ['sh', '-c', 'exit 0']\n"));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    fixture.add("parent");
    fixture.add("blocker");
    let parent = &fixture.ok(&["status", &fixture.id("parent")])["workspace"];
    let blocker = fixture.id("blocker");
    let repo = fixture.repo.to_str().unwrap();
    let start = [
        "start",
        "--wait",
        repo,
        "--branch",
        "child",
        "--agent",
        "waiter",
        "--add-blocker",
        &blocker,
    ];
    let blocker_path = fixture.ok(&["status", &blocker])["workspace"]["path"].clone();
    let blocker_path = Path::new(blocker_path.as_str().unwrap());
    fs::write(blocker_path.join("blocked-on"), "work\n").unwrap();
    git(blocker_path, &["add", "blocked-on"]);
    git(blocker_path, &["commit", "-q", "-m", "work"]);
    let output = scoped_command(&fixture, "parent", &start);
    assert!(output.status.success(), "{}", printed(&output));
    let queue = support::queued_entries(fixture.ok(&["queue"]));
    let [entry] = queue.as_array().unwrap().as_slice() else {
        panic!("{queue}");
    };
    assert_eq!(entry["name"], "child", "{entry}");
    assert!(
        (entry["blockers"].as_array().unwrap().iter()).any(|blocker| blocker == "blocker"),
        "{entry}"
    );
    let child = &fixture.ok(&["status", &fixture.id("child")])["workspace"];
    assert_eq!(child["parent"]["id"], parent["id"], "{child}");
    assert_eq!(child["state"], "preparing", "{child}");
    assert_eq!(
        child["preparation_waits"],
        serde_json::json!({"for": "blockers", "blocked_by": ["blocker"]}),
        "{child}"
    );
    let path = Path::new(child["path"].as_str().unwrap()).to_owned();
    assert!(!path.exists());
    fixture.ok(&["done", &blocker]);
    wait_until("the child's worktree", || path.join("blocked-on").exists());
}

#[test]
fn add_starts_agents_only_after_creation_and_preserves_workspace_on_exit() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1000\nmachine.overload.disk.enabled = false",
    ));
    let bin = fixture.root.path().join("add-agent-bin");
    fs::create_dir(&bin).unwrap();
    let inspection = fixture.root.path().join("agent-inspection.json");
    let directive = fixture.root.path().join("directive");
    for agent in ["codex", "claude"] {
        let stub = bin.join(agent);
        install_test_script_with_mode(
            &stub,
            r#"#!/bin/sh
"$SHOAL_TEST_BIN" --state-dir "$SHOAL_TEST_STATE" --json status > "$SHOAL_TEST_INSPECTION" || exit 99
test -f tracked || exit 98
test -z "$SHOAL_SHELL_DIRECTIVE" || exit 97
printf '%s\n' "$PWD" "$SHOAL_WORKSPACE" "$@"
exit 7
"#,
            0o700,
        );
    }
    install_fake_agents(&fixture, &["codex", "claude"]);
    let config_dir = fixture.root.path().join(".config/shoal");
    fs::create_dir_all(&config_dir).unwrap();
    for (name, agent) in [("add-codex", "codex"), ("add-claude", "claude")] {
        let output = fixture
            .command()
            .args([
                "start",
                "--wait",
                fixture.repo.to_str().unwrap(),
                "--branch",
                name,
                "--here",
            ])
            .args(["--agent", agent, "--", "literal spaces; $(false)"])
            .env("PATH", fixture.restricted_path(&bin))
            .env("SHOAL_TEST_BIN", support::shoal_binary())
            .env("SHOAL_TEST_STATE", fixture.root.path().join("state"))
            .env("SHOAL_TEST_INSPECTION", &inspection)
            .env("SHOAL_SHELL_DIRECTIVE", &directive)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
        let during: Value = serde_json::from_slice(&fs::read(&inspection).unwrap()).unwrap();
        assert_eq!(during["workspace"]["name"], name);
        assert_eq!(during["executions"].as_array().unwrap().len(), 1);
        let after = fixture.ok(&["status", &fixture.id(name)]);
        assert_eq!(after["executions"], serde_json::json!([]));
        let path = after["workspace"]["path"].as_str().unwrap();
        assert!(Path::new(path).join("tracked").exists());
        assert_eq!(fs::read_to_string(&directive).unwrap(), format!("{path}\n"));
        let args = format!("{name}\nliteral spaces; $(false)\n");
        assert!(
            strip_shoal_arguments(&String::from_utf8(output.stdout).unwrap(), '\n').ends_with(
                &format!("{}\n{args}", fs::canonicalize(path).unwrap().display())
            )
        );
    }

    fs::remove_file(&inspection).unwrap();
    let output = fixture
        .command()
        .args([
            "start",
            "--wait",
            fixture.repo.to_str().unwrap(),
            "--branch",
            "bad-base",
            "--base",
            "missing-ref",
            "--here",
            "--agent",
            "codex",
        ])
        .env("PATH", fixture.restricted_path(&bin))
        .env("SHOAL_TEST_BIN", support::shoal_binary())
        .env("SHOAL_TEST_INSPECTION", &inspection)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!inspection.exists());

    // A missing executable is refused before any worktree is created.
    fs::remove_file(bin.join("codex")).unwrap();
    fs::write(config_dir.join("config.toml"), "").unwrap();
    let add = |name: &str| {
        fixture
            .command()
            .args([
                "start",
                "--wait",
                fixture.repo.to_str().unwrap(),
                "--branch",
                name,
                "--here",
                "--agent",
                "codex",
            ])
            .env("PATH", fixture.restricted_path(&bin))
            .output()
            .unwrap()
    };
    assert!(!add("missing-agent").status.success());
    assert!(
        !fixture
            .run(&["status", &fixture.id("missing-agent")])
            .status
            .success()
    );

    // A launch that fails only once it starts leaves the worktree for retry.
    fs::write(
        config_dir.join("config.toml"),
        "[agents.codex]\ncommand = ['{path}/missing-codex']\n",
    )
    .unwrap();
    let output = add("failed-agent");
    assert!(!output.status.success());
    let workspace = fixture.ok(&["status", &fixture.id("failed-agent")]);
    assert!(
        Path::new(workspace["workspace"]["path"].as_str().unwrap())
            .join("tracked")
            .exists()
    );
    assert_eq!(workspace["executions"], serde_json::json!([]));
    assert!(
        !fixture
            .run(&["start", "--wait", "--", "prompt without agent"])
            .status
            .success()
    );
}

#[test]
fn claude_app_opens_a_new_session_link_for_the_workspace() {
    let fixture = Fixture::new();
    let workspace = fixture.add("claude-app");
    let path = workspace["path"].as_str().unwrap();
    let bin = fixture.root.path().join("open-bin");
    install_test_script_with_mode(
        bin.join("open"),
        "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$@\"\nexit 7\n",
        0o700,
    );
    let output = fixture
        .command()
        .current_dir(path)
        .args(["open", "--app", "claude"])
        .env("PATH", fixture.restricted_path(&bin))
        .output()
        .unwrap();
    if cfg!(target_os = "macos") {
        assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
        let folder = path.replace('/', "%2F");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{path}\nclaude://code/new?folder={folder}\n")
        );
    } else {
        assert!(!output.status.success());
    }
    // Arguments the app cannot take are refused before a workspace is picked.
    let output = fixture
        .command()
        .args(["open", "--app", "claude", "--", "--model", "opus"])
        .env("PATH", fixture.restricted_path(&bin))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"");
}

#[test]
fn start_in_forwards_arguments_without_starting_real_agents() {
    let fixture = Fixture::new();
    let workspace = fixture.add("shortcut");
    let bin = fixture.root.path().join("stub-bin");
    install_fake_agents(&fixture, &["claude", "codex"]);
    for agent in ["claude", "codex"] {
        let path = bin.join(agent);
        install_test_script_with_mode(
            &path,
            "#!/bin/sh\nprintf '%s\\n' \"$SHOAL_WORKSPACE\" \"$@\"\n",
            0o700,
        );
        let output = fixture
            .command()
            .args([
                "start",
                "--in",
                &fixture.id("shortcut"),
                "--here",
                "--agent",
                agent,
                "--",
                "--version",
                "hello with spaces",
            ])
            .env("PATH", fixture.restricted_path(&bin))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            strip_shoal_arguments(&String::from_utf8(output.stdout).unwrap(), '\n'),
            "shortcut\n--version\nhello with spaces\n"
        );
    }
    // Current-directory resolution supplies an ID internally; Claude's
    // environment still names the human workspace, as after an fzf selection.
    for target in [Some(workspace["id"].as_str().unwrap()), None] {
        let mut command = fixture.command();
        command
            .current_dir(workspace["path"].as_str().unwrap())
            .args(["start", "--wait", "--here", "--agent", "claude", "--in"]);
        if let Some(target) = target {
            command.arg(target);
        }
        let output = command
            .env("PATH", fixture.restricted_path(&bin))
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            strip_shoal_arguments(&String::from_utf8(output.stdout).unwrap(), '\n'),
            "shortcut\n"
        );
    }
}

#[test]
fn agents_start_only_through_start_and_their_names_say_so() {
    let fixture = Fixture::new();
    fixture.add("named");
    let bin = fixture.root.path().join("stub-bin");
    install_test_script_with_mode(
        bin.join("claude"),
        "#!/bin/sh\ntouch \"$HOME/ran\"\n",
        0o700,
    );
    let run = fixture
        .command()
        .args(["run", "claude", "--workspace", &fixture.id("named")])
        .env("PATH", fixture.restricted_path(&bin))
        .output()
        .unwrap();
    assert!(!run.status.success(), "{}", printed(&run));
    let error = String::from_utf8_lossy(&run.stderr);
    assert!(error.contains("shoal start --in"), "{error}");
    assert!(!fixture.root.path().join("ran").exists());
    // A configured command may take an agent's name; it runs as configured.
    fs::create_dir_all(fixture.root.path().join(".config/shoal")).unwrap();
    fs::write(
        fixture.root.path().join(".config/shoal/config.toml"),
        "[commands]\nclaude = ['sh', '-c', 'echo configured']\n",
    )
    .unwrap();
    let output = fixture.run(&["run", "claude", "--workspace", &fixture.id("named")]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(output.stdout, b"configured\n");
}

#[test]
fn start_in_starts_an_existing_workspaces_worker_on_its_task() {
    let fixture = Fixture::new();
    fixture.add("existing");
    let bin = fixture.root.path().join("stub-bin");
    install_test_script_with_mode(
        bin.join("claude"),
        "#!/bin/sh\nprintf '%s\\n' \"$SHOAL_WORKSPACE\" \"$@\"\n",
        0o700,
    );
    install_fake_agents(&fixture, &["claude"]);
    let start = |args: &[&str]| {
        fixture
            .command()
            .args([
                "start",
                "--in",
                &fixture.id("existing"),
                "--agent",
                "claude",
            ])
            .args(args)
            .env("PATH", fixture.restricted_path(&bin))
            .output()
            .unwrap()
    };
    let output = start(&["--here", "--", "Fix the login", "retries"]);
    assert!(output.status.success(), "{}", printed(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let launched = strip_shoal_arguments(&stdout, '\n');
    // The agent runs in the workspace with the arguments after `--`.
    let lines: Vec<_> = launched
        .lines()
        .skip_while(|line| *line != "existing")
        .collect();
    assert_eq!(
        lines,
        ["existing", "Fix the login", "retries"],
        "{launched}"
    );
    // No space was created.
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
    // A new space's flags are refused before anything starts.
    let refused = start(&["--here", "--name", "Other"]);
    assert!(!refused.status.success(), "{}", printed(&refused));
}

#[test]
fn start_branch_opens_or_creates_its_branch_as_typed() {
    let fixture = Fixture::new();
    let repo = fixture.repo.to_str().unwrap();
    git(&fixture.repo, &["branch", "kept"]);
    git(&fixture.repo, &["branch", "topic"]);
    let opened = fixture.ok(&["create", repo, "--branch", "kept"]);
    assert_eq!(opened["branch"], "kept");
    // A new branch takes the name as typed; one an existing branch blocks is
    // refused rather than suffixed.
    let created = fixture.ok(&["create", repo, "--branch", "fresh/part"]);
    assert_eq!(created["branch"], "fresh/part");
    let blocked = fixture.run(&["create", repo, "--branch", "topic/part"]);
    assert!(!blocked.status.success(), "{}", printed(&blocked));
    // A branch a workspace has takes the start into it, which refuses what
    // only a new workspace takes.
    let into = fixture.run(&["create", repo, "--branch", "kept", "--name", "Other"]);
    assert!(!into.status.success(), "{}", printed(&into));
    assert!(
        String::from_utf8_lossy(&into.stderr).contains("--in"),
        "{}",
        printed(&into)
    );
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 2);
    // A remote branch reaches the workspace of its local name only where
    // that branch tracks it.
    let origin = fixture.root.path().join("origin.git");
    git(
        &fixture.repo,
        &["clone", "--bare", ".", origin.to_str().unwrap()],
    );
    git(
        &fixture.repo,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&fixture.repo, &["fetch", "origin"]);
    let untracked = fixture.run(&["create", repo, "--branch", "origin/kept"]);
    assert!(
        String::from_utf8_lossy(&untracked.stderr).contains("does not track"),
        "{}",
        printed(&untracked)
    );
}

#[test]
fn an_issue_start_reopening_a_busy_workspace_is_refused() {
    let fixture = Fixture::new();
    fixture.add_github_origin();
    fixture.script_github(&github_issue(37, "Sort the queue", "Body."));
    let repo = fixture.repo.to_str().unwrap();
    let bin = fixture.root.path().join("stub-bin");
    let claude = bin.join("claude");
    install_fake_agents(&fixture, &["claude"]);
    let start = |args: &[&str]| {
        let mut command = fixture.command();
        command
            .args(args)
            .args(["--here", "--agent", "claude"])
            .env("PATH", fixture.restricted_path(&bin));
        command
    };
    // The issue's workspace, whose first agent has exited.
    install_test_script_with_mode(&claude, "#!/bin/sh\n", 0o700);
    let opened = start(&["--json", "start", "--wait", "37", "--repo", repo])
        .output()
        .unwrap();
    assert!(opened.status.success(), "{}", printed(&opened));
    let id = fixture.ok(&["list"])[0]["id"].as_str().unwrap().to_owned();
    let release = fixture.root.path().join("release");
    install_test_script_with_mode(
        &claude,
        format!(
            "#!/bin/sh\nwhile [ ! -e '{}' ]; do sleep 0.1; done\n",
            release.display()
        ),
        0o700,
    );
    let mut first = start(&["start", "--in", &id]).spawn().unwrap();
    wait_until("the worker's execution", || {
        let status = fixture.ok(&["status", &id]);
        !status["executions"].as_array().unwrap().is_empty()
    });
    // Starting on the issue again reopens its workspace, as its worker.
    let second = start(&["start", "--wait", "37", "--repo", repo])
        .output()
        .unwrap();
    fs::write(&release, "").unwrap();
    assert!(first.wait().unwrap().success());
    let error = String::from_utf8(second.stderr).unwrap();
    assert!(error.contains("shoal attach"), "{error}");
}

#[test]
fn start_in_starts_the_worker_on_its_workspaces_closed_issue() {
    let fixture = Fixture::new();
    fixture.add_github_origin();
    fixture.script_github(&github_issue(37, "Sort the queue", "Body."));
    let repo = fixture.repo.to_str().unwrap();
    let bin = fixture.root.path().join("stub-bin");
    install_test_script_with_mode(
        bin.join("claude"),
        "#!/bin/sh\nprintf '%s\\n' \"$@\"\n",
        0o700,
    );
    install_fake_agents(&fixture, &["claude"]);
    let start = |args: &[&str]| {
        fixture
            .command()
            .args(args)
            .args(["--here", "--agent", "claude"])
            .env("PATH", fixture.restricted_path(&bin))
            .output()
            .unwrap()
    };
    let opened = start(&["start", "--wait", "37", "--repo", repo]);
    assert!(opened.status.success(), "{}", printed(&opened));
    let id = fixture.ok(&["list"])[0]["id"].as_str().unwrap().to_owned();
    // The issue closed meanwhile; the workspace's work goes on.
    let mut closed = github_issue(37, "Sort the queue", "Body.");
    closed["GET repos/team/project/issues/37"]["body"]["state"] = "closed".into();
    fixture.script_github(&closed);
    let output = start(&["start", "--in", &id]);
    assert!(output.status.success(), "{}", printed(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Sort the queue"), "{stdout}");
}

#[test]
fn a_start_on_a_workspaces_branch_takes_a_mode_only_that_workspace_defines() {
    let fixture = Fixture::with_config(Some("[agents.quick]\ncommand = ['sh', '-c', 'exit 0']\n"));
    let workspace = fixture.add("topic");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(
        path.join(".shoal.toml"),
        "[modes.triage]\ninstructions = 'Triage it.'\n",
    )
    .unwrap();
    let repo = fixture.repo.to_str().unwrap();
    // The branch's workspace takes the start, as --in does, with its modes.
    let output = fixture.run(&[
        "start", "--wait", repo, "--branch", "topic", "--mode", "triage", "--here", "--agent",
        "quick",
    ]);
    assert!(output.status.success(), "{}", printed(&output));
    let status = fixture.ok(&["status", &fixture.id("topic")]);
    assert_eq!(status["workspace"]["mode"], "triage", "{status}");
}

#[test]
fn start_in_refuses_a_second_worker_beside_a_running_one() {
    let fixture = Fixture::new();
    fixture.add("busy");
    let bin = fixture.root.path().join("stub-bin");
    let release = fixture.root.path().join("release");
    install_test_script_with_mode(
        bin.join("claude"),
        format!(
            "#!/bin/sh\nwhile [ ! -e '{}' ]; do sleep 0.1; done\n",
            release.display()
        ),
        0o700,
    );
    install_fake_agents(&fixture, &["claude"]);
    let start = || {
        let mut command = fixture.command();
        command
            .args(["start", "--in", &fixture.id("busy"), "--agent", "claude"])
            .args(["--here"])
            .env("PATH", fixture.restricted_path(&bin));
        command
    };
    let mut first = start().spawn().unwrap();
    wait_until("the first worker's execution", || {
        let status = fixture.ok(&["status", &fixture.id("busy")]);
        !status["executions"].as_array().unwrap().is_empty()
    });
    let second = start().output().unwrap();
    fs::write(&release, "").unwrap();
    assert!(first.wait().unwrap().success());
    assert!(!second.status.success(), "{}", printed(&second));
    let error = String::from_utf8(second.stderr).unwrap();
    assert!(error.contains("shoal attach"), "{error}");
}

#[test]
fn workspace_agents_get_the_agent_and_workspaces_directories_ahead_of_their_prompt() {
    let fixture = Fixture::new();
    // Every agent gets the configured agent directories.
    let agent_tmp = fixture.root.path().join("agent-tmp");
    fs::create_dir(&agent_tmp).unwrap();
    let config = fixture.root.path().join(".config/shoal/config.toml");
    let text = fs::read_to_string(&config).unwrap();
    let text = format!("agent.dirs = ['/tmp', '{}']\n{text}", agent_tmp.display());
    fs::write(&config, text).unwrap();
    assert!(fixture.run(&["config", "reload"]).status.success());
    let agent_tmp = format!(
        "--add-dir={}",
        fs::canonicalize(&agent_tmp).unwrap().display()
    );
    let workspace = fixture.add("directories");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let directory = fs::canonicalize(path.parent().unwrap()).unwrap();
    let directory = directory.to_str().unwrap();
    let bin = fixture.root.path().join("directory-bin");
    for agent in ["codex", "claude", "pi"] {
        let stub = bin.join(agent);
        install_test_script_with_mode(&stub, "#!/bin/sh\nprintf '%s\\0' \"$@\"\n", 0o700);
    }
    install_fake_agents(&fixture, &["codex", "claude", "pi"]);
    let claude_dir = format!("--add-dir={directory}");
    // Every agent may also read `/tmp`, the default agent directory.
    let tmp_dir = format!("--add-dir={}", fs::canonicalize("/tmp").unwrap().display());
    for (agent, expected) in [
        ("claude", vec![claude_dir.as_str(), "user prompt"]),
        ("codex", vec!["--add-dir", directory, "user prompt"]),
        ("pi", vec!["user prompt"]),
    ] {
        let output = fixture
            .command()
            .args([
                "start",
                "--in",
                &fixture.id("directories"),
                "--here",
                "--agent",
                agent,
                "--",
                "user prompt",
            ])
            .env("PATH", fixture.restricted_path(&bin))
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        let stdout = String::from_utf8(output.stdout).unwrap();
        let args = strip_guidance(&stdout, '\0');
        let args: Vec<_> = args.split('\0').filter(|arg| !arg.is_empty()).collect();
        assert!(
            args.windows(expected.len())
                .any(|window| window == expected),
            "{agent}: {args:?}"
        );
        if agent == "pi" {
            assert!(!args.iter().any(|arg| arg.contains("add-dir")), "{args:?}");
        }
        if agent == "claude" {
            assert!(args.contains(&tmp_dir.as_str()), "{args:?}");
            assert!(args.contains(&agent_tmp.as_str()), "{args:?}");
        }
    }
}

#[test]
fn agents_run_with_the_requested_or_configured_model_and_effort() {
    let fixture = Fixture::new();
    fixture.add("models");
    let config_dir = fixture.root.path().join(".config/shoal");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.toml"),
        "[agent]\ndefault = 'pi'\nmodel = 'pi-model'\n[agents.codex]\nmodel = 'gpt'\neffort = 'low'\n",
    )
    .unwrap();
    let bin = fixture.root.path().join("model-bin");
    for agent in ["codex", "claude", "pi"] {
        install_test_script_with_mode(
            bin.join(agent),
            "#!/bin/sh\nprintf '%s\\0' \"$@\" \"effort=${CLAUDE_CODE_EFFORT_LEVEL-unset}\"\n",
            0o700,
        );
    }
    install_fake_agents(&fixture, &["codex", "claude", "pi"]);
    let launch = |args: &[&str]| {
        fixture
            .command()
            .args(args)
            .env("PATH", fixture.restricted_path(&bin))
            .env("CLAUDE_CODE_EFFORT_LEVEL", "inherited")
            .output()
            .unwrap()
    };
    let arguments = |output: std::process::Output| {
        assert!(output.status.success(), "{}", printed(&output));
        let stdout = String::from_utf8(output.stdout).unwrap();
        stdout.split('\0').map(str::to_owned).collect::<Vec<_>>()
    };
    let contains = |args: &[String], expected: &[&str]| {
        args.windows(expected.len())
            .any(|window| window == expected)
    };
    let repo = fixture.repo.to_str().unwrap();
    // Flags override the tool's configuration, and Claude's effort variable
    // follows its flag.
    let claude = arguments(launch(&[
        "start",
        "--wait",
        repo,
        "--branch",
        "models-claude",
        "--here",
        "--agent",
        "claude",
        "--model",
        "opus",
        "--effort",
        "high",
    ]));
    assert!(
        contains(&claude, &["--model", "opus", "--effort", "high"]),
        "{claude:?}"
    );
    assert!(claude.contains(&"effort=high".to_owned()), "{claude:?}");
    let codex = arguments(launch(&[
        "start",
        "--wait",
        repo,
        "--branch",
        "models-codex",
        "--here",
        "--agent",
        "codex",
        "--effort",
        "medium",
    ]));
    assert!(
        contains(
            &codex,
            &["-m", "gpt", "-c", "model_reasoning_effort=\"medium\""]
        ),
        "{codex:?}"
    );
    // A tool without a template refuses the model `[agent]` sets for it.
    let output = launch(&[
        "start",
        "--in",
        &fixture.id("models"),
        "--here",
        "--agent",
        "pi",
    ]);
    assert!(!output.status.success(), "{}", printed(&output));
    // An addition refuses it before creating anything.
    let output = launch(&[
        "start",
        "--wait",
        repo,
        "--branch",
        "unsupported",
        "--agent",
        "pi",
        "--model",
        "m1",
    ]);
    assert!(!output.status.success(), "{}", printed(&output));
    let workspaces = fixture.ok(&["list"]);
    assert!(
        !workspaces.to_string().contains("unsupported"),
        "{workspaces}"
    );
}

#[test]
fn worker_rules_resolve_per_launch_and_reach_native_instruction_options() {
    let fixture = Fixture::new();
    let workspace = fixture.add("instructions");
    let path = Path::new(workspace["path"].as_str().unwrap());
    let config_dir = fixture.root.path().join(".config/shoal");
    fs::create_dir_all(config_dir.join("rules")).unwrap();
    fs::write(
        config_dir.join("rules/worker.md"),
        "global {workspace} {branch}",
    )
    .unwrap();
    let bin = fixture.root.path().join("template-bin");
    for agent in ["codex", "claude"] {
        let stub = bin.join(agent);
        install_test_script_with_mode(&stub, "#!/bin/sh\nprintf '%s\\0' \"$@\"\n", 0o700);
    }
    install_fake_agents(&fixture, &["codex", "claude"]);
    for (index, expected) in [
        "global instructions instructions".to_owned(),
        format!("repo {}", path.display()),
        "saved \"quotes\"\n$(false) {unknown}".to_owned(),
        String::new(),
        String::new(),
    ]
    .into_iter()
    .enumerate()
    {
        if index == 1 {
            fs::create_dir_all(path.join(".shoal/rules")).unwrap();
            fs::write(path.join(".shoal/rules/worker.md"), "repo {path}").unwrap();
        }
        if index == 4 {
            fs::write(config_dir.join("rules/worker.md"), "").unwrap();
        }
        if index >= 2 {
            let local = fixture.root.path().join("local.toml");
            fs::write(
                &local,
                format!(
                    "rules.worker.text = {}",
                    toml::Value::String(expected.clone())
                ),
            )
            .unwrap();
            fixture.save_local_config(fixture.repo.to_str().unwrap(), &local);
        }
        let expected = if index == 4 {
            String::new()
        } else if index == 0 || expected.is_empty() {
            "global instructions instructions".to_owned()
        } else {
            format!("global instructions instructions\n\n{expected}")
        };
        for agent in ["codex", "claude"] {
            let output = fixture
                .command()
                .args([
                    "start",
                    "--in",
                    &fixture.id("instructions"),
                    "--here",
                    "--agent",
                    agent,
                    "--",
                    "user prompt",
                ])
                .env("PATH", fixture.restricted_path(&bin))
                .output()
                .unwrap();
            assert!(output.status.success(), "{}", printed(&output));
            let stdout = String::from_utf8(output.stdout).unwrap();
            let args = without_launch_arguments(&stdout.split('\0').collect::<Vec<_>>());
            let instructions = if agent == "claude" {
                assert_eq!(args[0], "--append-system-prompt");
                args[1].to_owned()
            } else {
                assert_eq!(args[0], "-c");
                let setting: toml::Value = toml::from_str(args[1]).unwrap();
                setting["developer_instructions"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            };
            assert_eq!(after_guidance(&instructions), expected);
            assert_eq!(args[2], "user prompt");
        }
    }
}

#[test]
fn a_starting_subagent_learns_which_workspace_it_works_in() {
    let fixture = Fixture::new();
    let parent = fixture.add("parent");
    let split = scoped_command(&fixture, "parent", &["create", "--branch", "child"]);
    assert!(split.status.success(), "{}", printed(&split));
    let child: Value = serde_json::from_slice(&split.stdout).unwrap();
    let brief = |cwd: &Value| {
        let input = serde_json::json!({"hook_event_name": "SubagentStart", "cwd": cwd});
        let output: Value =
            serde_json::from_str(&scoped_hook(&fixture, "parent", "subagent-start", input))
                .unwrap();
        assert_eq!(
            output["hookSpecificOutput"]["hookEventName"],
            "SubagentStart"
        );
        output["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    // Started in a child's worktree, it works there.
    let inside = brief(&child["path"]);
    assert!(inside.contains("workspace child"), "{inside}");
    // Started in its agent's workspace, it is told that workspace.
    let beside = brief(&parent["path"]);
    assert!(beside.contains("workspace parent"), "{beside}");
    assert!(!beside.contains("workspace child"), "{beside}");
}

#[test]
fn open_hands_workspaces_to_desktop_apps_without_cli_flags_or_execution_records() {
    let fixture = Fixture::new();
    let workspace = fixture.add("desktop");
    let path = workspace["path"].as_str().unwrap();
    let bin = fixture.root.path().join("desktop-bin");
    for program in ["codex", "t3"] {
        let stub = bin.join(program);
        install_test_script_with_mode(
            &stub,
            "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$@\"\nexit 7\n",
            0o700,
        );
        for explicit in [true, false] {
            let mut command = fixture.command();
            command.args(["open", "--app", program]);
            if explicit {
                command.arg(fixture.id("desktop"));
            } else {
                command.current_dir(path);
            }
            let output = command
                .args(["--", "--example", "literal spaces; $(false)"])
                .env("PATH", fixture.restricted_path(&bin))
                .output()
                .unwrap();
            assert_eq!(
                output.status.code(),
                Some(7),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                format!(
                    "{}\napp\n{path}\n--example\nliteral spaces; $(false)\n",
                    fs::canonicalize(path).unwrap().display()
                )
            );
            assert_eq!(
                fixture.ok(&["status", &fixture.id("desktop")])["executions"],
                serde_json::json!([])
            );
        }
    }
    fixture.add("other");
    for app in ["codex", "t3"] {
        let output = fixture
            .command()
            .args([
                "run",
                "--workspace",
                &fixture.id("desktop"),
                "--",
                support::shoal_binary(),
                "open",
                "--app",
                app,
                &fixture.id("other"),
            ])
            .env("PATH", fixture.restricted_path(&bin))
            .output()
            .unwrap();
        assert!(!output.status.success());
    }
    // Without --app, the only installed app opens, and several need it
    // without a terminal to pick on. An installed Claude app counts too.
    let claude = cfg!(target_os = "macos") && Path::new("/Applications/Claude.app").exists();
    let codex_only = fixture.root.path().join("codex-only-bin");
    install_test_script_with_mode(
        codex_only.join("codex"),
        "#!/bin/sh\nprintf '%s\\n' \"$@\"\nexit 7\n",
        0o700,
    );
    let open = |bin: &Path| {
        fixture
            .command()
            .args(["open", &fixture.id("desktop")])
            .env("PATH", fixture.restricted_path(bin))
            .output()
            .unwrap()
    };
    let output = open(&codex_only);
    if !claude {
        assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("app\n{path}\n")
        );
    }
    let output = open(&bin);
    assert!(!output.status.success(), "{}", printed(&output));
    assert_eq!(output.stdout, b"");
    // `app.default` chooses among them.
    let config = Path::new(path).join(".shoal.toml");
    fs::write(&config, "[app]\ndefault = 'codex'\n").unwrap();
    let output = open(&bin);
    assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.ends_with(&format!("app\n{path}\n")), "{stdout}");
    fs::remove_file(&config).unwrap();
    // Without a Codex on PATH, opening fails instead of reaching the
    // runner's own installation.
    let output = fixture
        .command()
        .args(["open", "--app", "codex", &fixture.id("desktop")])
        .env("PATH", fixture.system_path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", printed(&output));
}

/// Where a desktop app opened and the directories its config trusts.
type HandOff = (PathBuf, std::collections::BTreeSet<PathBuf>);

/// A fixture whose chat agent hands its chat to the Codex app with
/// `shoal open`, whose stub records where it opened and what it trusts.
fn chat_opening_fixture() -> Fixture {
    let fixture = Fixture::with_config(Some(
        "[agents.claude]\ncommand = ['sh', '-c', '. \"$HOME/chat-agent.sh\"', 'agent']\n",
    ));
    let home = fixture.root.path();
    fs::write(
        home.join("chat-agent.sh"),
        format!(
            "echo \"$SHOAL_SPACE\" > \"$HOME/chat-id\"\n\
             '{}' open --app codex < /dev/null > /dev/null 2> \"$HOME/open-error\"\n\
             echo $? > \"$HOME/open-status\"\n",
            support::shoal_binary(),
        ),
    )
    .unwrap();
    install_test_script(
        home.join("bin/codex"),
        "#!/bin/sh\npwd -P > \"$HOME/codex-dir\"\nmv \"$HOME/.codex/config.toml\" \"$HOME/codex-config\"\n",
    );
    fixture
}

/// What `shoal open --app codex` hands the app for the chat `start`, run
/// from `here`, starts: as the chat's agent runs it, then as the user runs it
/// naming the chat.
fn chat_hand_offs(fixture: &Fixture, here: &Path, start: &[&str]) -> [HandOff; 2] {
    let home = fixture.root.path();
    let (output, transcript) =
        fixture.interactive_command(fixture.command().current_dir(here).args(start), "");
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    let status = fs::read_to_string(home.join("open-status")).unwrap();
    let error = fs::read_to_string(home.join("open-error")).unwrap();
    assert_eq!(status.trim(), "0", "{error}");
    let in_chat = hand_off(home);
    let chat = fs::read_to_string(home.join("chat-id")).unwrap();
    let output = fixture
        .command()
        .args(["open", "--app", "codex", chat.trim()])
        .env("PATH", fixture.restricted_path(&home.join("bin")))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    [in_chat, hand_off(home)]
}

/// The [`HandOff`] the stub Codex app recorded in `home`.
fn hand_off(home: &Path) -> HandOff {
    let directory = fs::read_to_string(home.join("codex-dir")).unwrap();
    let config: toml::Value =
        toml::from_str(&fs::read_to_string(home.join("codex-config")).unwrap()).unwrap();
    let trusted = (config["projects"].as_table().unwrap().keys())
        .map(|path| fs::canonicalize(path).unwrap())
        .collect();
    (PathBuf::from(directory.trim_end()), trusted)
}

/// The registered checkout and workspaces directory of the fixture's
/// repository, which its chats' launches trust.
fn repository_trust(fixture: &Fixture) -> std::collections::BTreeSet<PathBuf> {
    let repository = fixture.ok(&["repo", "ls"])[0].clone();
    ["path", "workspaces_dir"]
        .into_iter()
        .map(|key| fs::canonicalize(repository[key].as_str().unwrap()).unwrap())
        .collect()
}

#[test]
fn open_hands_a_chat_in_a_checkout_to_a_desktop_app_there() {
    let fixture = chat_opening_fixture();
    let start = ["start", "--mode", "chat", "--here", "--agent", "claude"];
    let hand_offs = chat_hand_offs(&fixture, &fixture.repo, &start);
    let checkout = fs::canonicalize(&fixture.repo).unwrap();
    for hand_off in hand_offs {
        assert_eq!(hand_off, (checkout.clone(), repository_trust(&fixture)));
    }
}

#[test]
fn open_hands_a_chat_in_a_worktree_to_a_desktop_app_there() {
    let fixture = chat_opening_fixture();
    let workspace = fixture.add("worker");
    let worktree = fs::canonicalize(workspace["path"].as_str().unwrap()).unwrap();
    let id = fixture.id("worker");
    let start = [
        "start", "--in", &id, "--mode", "chat", "--here", "--agent", "claude",
    ];
    let hand_offs = chat_hand_offs(&fixture, fixture.root.path(), &start);
    for hand_off in hand_offs {
        assert_eq!(hand_off, (worktree.clone(), repository_trust(&fixture)));
    }
}

#[test]
fn open_hands_a_chat_without_a_repository_to_a_desktop_app_in_root_dir() {
    let fixture = chat_opening_fixture();
    let start = [
        "start",
        "--mode",
        "orchestrate",
        "--here",
        "--agent",
        "claude",
    ];
    let hand_offs = chat_hand_offs(&fixture, fixture.root.path(), &start);
    let root = fs::canonicalize(fixture.root.path().join("shoal")).unwrap();
    for hand_off in hand_offs {
        assert_eq!(hand_off, (root.clone(), [root.clone()].into()));
    }
}

#[test]
fn trust_entries_follow_the_config_directories_env_gives_agents() {
    // A launch can fail after trust is written, here at its diff base.
    let fixture = Fixture::with_config(Some(
        "[agents.claude]\ncommand = ['claude', '{diff_base}']\n",
    ));
    let home = fixture.root.path();
    // Each workspace's agents get their own directories, from the global
    // config and from the worktree's file.
    let config = home.join(".config/shoal/config.toml");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str(&format!(
        "[env]\nCODEX_HOME = '{}/codex-{{workspace}}'\n",
        home.display()
    ));
    fs::write(&config, text).unwrap();
    assert!(fixture.run(&["config", "reload"]).status.success());
    install_test_script(
        fixture.repo.join("pre-remove.sh"),
        "#!/bin/sh\ntest ! -f fail-removal || exit 3\n",
    );
    commit_resource_config(
        &fixture.repo,
        &format!(
            "hooks.pre_remove = 'pre-remove.sh'\n[env]\nCLAUDE_CONFIG_DIR = '{}/claude-{{workspace}}'\n",
            home.display()
        ),
    );
    fixture.ok(&[
        "repo",
        "add",
        fixture.repo.to_str().unwrap(),
        "--name",
        "configured",
    ]);
    fixture.add("early");
    git(&fixture.repo, &["branch", "side"]);
    fixture.ok(&[
        "create",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "late",
        "--base",
        "side",
    ]);
    git(&fixture.repo, &["branch", "-D", "side"]);
    let first = fixture.add("first");
    let first_path = Path::new(first["path"].as_str().unwrap()).to_owned();
    let second = fixture.add("second");
    let second_path = Path::new(second["path"].as_str().unwrap());
    let repository = fixture.ok(&["repo", "ls"])[0].clone();
    let directory = fs::canonicalize(repository["workspaces_dir"].as_str().unwrap()).unwrap();
    let checkout = fs::canonicalize(repository["path"].as_str().unwrap()).unwrap();
    install_test_script(home.join("bin/claude"), "#!/bin/sh\nexit 0\n");

    for workspace in ["early", "first"] {
        assert!(
            fixture
                .run(&[
                    "start",
                    "--in",
                    &fixture.id(workspace),
                    "--here",
                    "--agent",
                    "claude"
                ])
                .status
                .success()
        );
    }
    assert!(
        !fixture
            .run(&[
                "start",
                "--in",
                &fixture.id("late"),
                "--here",
                "--agent",
                "claude"
            ])
            .status
            .success()
    );
    assert!(home.join("claude-late/.claude.json").exists());
    let root: Value =
        serde_json::from_str(&fs::read_to_string(home.join("claude-first/.claude.json")).unwrap())
            .unwrap();
    for key in [&checkout, &directory] {
        assert_eq!(
            root["projects"][key.to_str().unwrap()]["hasTrustDialogAccepted"],
            true
        );
    }
    assert!(!home.join(".claude.json").exists());

    // Removing the repository clears them there too, though one workspace
    // went before and another in an earlier, failed attempt.
    for workspace in ["early", "first"] {
        let codex = home.join(format!("codex-{workspace}/config.toml"));
        fs::create_dir_all(codex.parent().unwrap()).unwrap();
        fs::write(
            &codex,
            format!(
                "[projects]\n{} = {{ trust_level = 'trusted' }}\n{} = {{ trust_level = 'trusted' }}\n'/keep' = {{ trust_level = 'trusted' }}\n",
                toml_edit::Key::new(checkout.to_str().unwrap()),
                toml_edit::Key::new(directory.to_str().unwrap()),
            ),
        )
        .unwrap();
    }
    // Removal cleans where the agents ran, not where `[env]` points now.
    fs::write(
        &config,
        fs::read_to_string(&config)
            .unwrap()
            .replace("/codex-{workspace}", "/codex-changed-{workspace}"),
    )
    .unwrap();
    assert!(fixture.run(&["config", "reload"]).status.success());
    fixture.ok(&["rm", "--wait", &fixture.id("early"), "--yes"]);
    fs::write(second_path.join("fail-removal"), "busy").unwrap();
    assert!(
        !fixture
            .run(&["repo", "rm", "configured", "--yes"])
            .status
            .success()
    );
    assert!(!first_path.exists());
    fs::remove_file(second_path.join("fail-removal")).unwrap();
    fixture.ok(&["repo", "rm", "configured", "--yes"]);
    // `/tmp`, an `agent.dirs` entry outside the repository, stays trusted.
    let tmp = fs::canonicalize("/tmp").unwrap();
    let kept = serde_json::json!({tmp.to_str().unwrap(): {"hasTrustDialogAccepted": true}});
    for workspace in ["early", "first", "late"] {
        let claude = home.join(format!("claude-{workspace}/.claude.json"));
        let root: Value = serde_json::from_str(&fs::read_to_string(&claude).unwrap()).unwrap();
        assert_eq!(root["projects"], kept, "{workspace}");
    }
    for workspace in ["early", "first"] {
        let codex = home.join(format!("codex-{workspace}/config.toml"));
        let codex: toml::Value = toml::from_str(&fs::read_to_string(&codex).unwrap()).unwrap();
        assert_eq!(
            codex["projects"],
            toml::toml! { "/keep" = { trust_level = "trusted" } }.into(),
            "{workspace}"
        );
    }
}

#[test]
fn launch_profiles_run_with_their_base_integration_and_own_environment() {
    let fixture = Fixture::new();
    let home = fixture.root.path();
    let config = home.join(".config/shoal/config.toml");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str(
        "[env]\nPROXY_URL = 'http://proxy'\nKEPT = 'kept'\n\
         \n[agents.claude-direct]\nbase = 'claude'\nenv = { CLAUDE_CONFIG_DIR = '~/direct' }\nenv_remove = ['PROXY_URL', 'INHERITED_TOKEN', 'WEB_PORT']\n[agents.claude-port]\nbase = 'claude'\nenv = { WEB_PORT = '1' }\n",
    );
    let chat_profile =
        "[agents.claude-chat]\nbase = 'claude-direct'\nenv = { CLAUDE_CONFIG_DIR = '~/chat' }\n";
    fs::write(&config, format!("{text}{chat_profile}")).unwrap();
    assert!(fixture.run(&["config", "reload"]).status.success());
    commit_resource_config(&fixture.repo, "[ports.web]\nenv = 'WEB_PORT'\n");
    fixture.ok(&[
        "repo",
        "add",
        fixture.repo.to_str().unwrap(),
        "--name",
        "profiled",
    ]);
    fixture.add("profiled");
    let port = fixture.ok(&["acquire", "port", "web", "--space", &fixture.id("profiled")]);
    let reserved = format!("WEB_PORT={}", port["port"]);
    let repository = fixture.ok(&["repo", "ls"])[0].clone();
    let checkout = fs::canonicalize(repository["path"].as_str().unwrap()).unwrap();
    install_test_script(
        home.join("bin/claude"),
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/claude-args\"\nenv > \"$HOME/claude-env\"\n",
    );
    let launch = |agent: &str| {
        let output = fixture
            .command()
            .args([
                "start",
                "--in",
                &fixture.id("profiled"),
                "--here",
                "--agent",
                agent,
            ])
            .env("INHERITED_TOKEN", "secret")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        (
            fs::read_to_string(home.join("claude-args")).unwrap(),
            fs::read_to_string(home.join("claude-env")).unwrap(),
        )
    };

    // The profile gets Claude's instructions and hooks with its own
    // environment, and trust lands in its config directory.
    let (args, env) = launch("claude-direct");
    for flag in ["--append-system-prompt\n", "--settings\n"] {
        assert!(args.contains(flag), "{args}");
    }
    let direct = home.join("direct");
    assert!(
        env.lines()
            .any(|line| line == format!("CLAUDE_CONFIG_DIR={}", direct.display())),
        "{env}"
    );
    assert!(env.lines().any(|line| line == "KEPT=kept"), "{env}");
    for removed in ["PROXY_URL=", "INHERITED_TOKEN="] {
        assert!(!env.lines().any(|line| line.starts_with(removed)), "{env}");
    }
    let root: Value =
        serde_json::from_str(&fs::read_to_string(direct.join(".claude.json")).unwrap()).unwrap();
    assert_eq!(
        root["projects"][checkout.to_str().unwrap()]["hasTrustDialogAccepted"],
        true
    );
    assert!(!home.join(".claude.json").exists());

    // Neither removing nor setting it moves a reserved port.
    assert!(env.lines().any(|line| line == reserved), "{env}");
    let (_, env) = launch("claude-port");
    assert!(env.lines().any(|line| line == reserved), "{env}");

    // Claude itself keeps the environment it inherits.
    let (_, env) = launch("claude");
    for kept in ["PROXY_URL=http://proxy", "INHERITED_TOKEN=secret"] {
        assert!(env.lines().any(|line| line == kept), "{env}");
    }
    assert!(!env.contains("CLAUDE_CONFIG_DIR="), "{env}");

    // A chat runs with its profile's environment and trusts the checkout in
    // the profile's config directory.
    let (output, transcript) = fixture.interactive_command(
        fixture
            .command()
            .current_dir(&fixture.repo)
            .env("INHERITED_TOKEN", "secret")
            .args([
                "start",
                "--mode",
                "chat",
                "--agent",
                "claude-chat",
                "--here",
            ]),
        "\n",
    );
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    let env = fs::read_to_string(home.join("claude-env")).unwrap();
    let chat = home.join("chat");
    assert!(
        env.lines()
            .any(|line| line == format!("CLAUDE_CONFIG_DIR={}", chat.display())),
        "{env}"
    );
    assert!(!env.contains("INHERITED_TOKEN="), "{env}");
    let trusted = |config: &Path| {
        let root: Value = serde_json::from_str(&fs::read_to_string(config).unwrap()).unwrap();
        root["projects"]
            .as_object()
            .unwrap()
            .contains_key(checkout.to_str().unwrap())
    };
    assert!(trusted(&chat.join(".claude.json")));

    // Removing the repository cleans where each profile ran, though one of
    // them is no longer configured.
    fs::write(&config, &text).unwrap();
    assert!(fixture.run(&["config", "reload"]).status.success());
    fixture.ok(&["repo", "rm", "profiled", "--yes"]);
    for config in [direct.join(".claude.json"), chat.join(".claude.json")] {
        assert!(!trusted(&config), "{}", config.display());
    }
}

#[test]
fn a_chat_runs_and_trusts_with_its_repositorys_env_without_a_worktrees() {
    let fixture = Fixture::new();
    let home = fixture.root.path();
    commit_resource_config(
        &fixture.repo,
        &format!(
            "[env]\nCLAUDE_CONFIG_DIR = '{}/claude-{{repo}}'\nSESSION = '{{workspace}}'\n",
            home.display()
        ),
    );
    fixture.ok(&[
        "repo",
        "add",
        fixture.repo.to_str().unwrap(),
        "--name",
        "configured",
    ]);
    let repository = fixture.ok(&["repo", "ls"])[0].clone();
    let checkout = fs::canonicalize(repository["path"].as_str().unwrap()).unwrap();
    install_test_script(
        home.join("bin/claude"),
        "#!/bin/sh\nenv > \"$HOME/claude-env\"\n",
    );

    let (output, transcript) = fixture.interactive_command(
        fixture
            .command()
            .current_dir(&fixture.repo)
            .args(["start", "--mode", "chat", "--agent", "claude", "--here"]),
        "\n",
    );

    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    let env = fs::read_to_string(home.join("claude-env")).unwrap();
    let config_dir = home.join("claude-configured");
    assert!(
        env.lines()
            .any(|line| line == format!("CLAUDE_CONFIG_DIR={}", config_dir.display())),
        "{env}"
    );
    assert!(
        !env.lines().any(|line| line.starts_with("SESSION=")),
        "{env}"
    );
    let root: Value =
        serde_json::from_str(&fs::read_to_string(config_dir.join(".claude.json")).unwrap())
            .unwrap();
    assert_eq!(
        root["projects"][checkout.to_str().unwrap()]["hasTrustDialogAccepted"],
        true
    );
    assert!(!home.join(".claude.json").exists());
}

#[test]
fn claude_launch_trusts_checkout_and_shared_repository_directory() {
    let fixture = Fixture::new();
    let home = fixture.root.path();
    let workspace = fixture.add("trusted");
    let path = fs::canonicalize(workspace["path"].as_str().unwrap()).unwrap();
    let repository = fixture.ok(&["repo", "ls"])[0].clone();
    let directory = fs::canonicalize(repository["workspaces_dir"].as_str().unwrap()).unwrap();
    // Claude Code keys a worktree's trust by the repository checkout.
    let checkout = fs::canonicalize(repository["path"].as_str().unwrap()).unwrap();
    // `agent.dirs`, `/tmp` by default, is outside both, so it gets its own.
    let tmp = fs::canonicalize("/tmp").unwrap();
    let keys = [checkout.as_path(), directory.as_path(), tmp.as_path()];
    let bin = home.join("bin");
    install_test_script(bin.join("claude"), "#!/bin/sh\nexit 0\n");
    let config = home.join(".claude.json");

    // First launch creates a trusted entry even before Claude has a config.
    assert!(
        fixture
            .run(&[
                "start",
                "--in",
                &fixture.id("trusted"),
                "--here",
                "--agent",
                "claude"
            ])
            .status
            .success()
    );
    let root: Value = serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
    for path in keys {
        assert_eq!(
            root["projects"][path.to_str().unwrap()]["hasTrustDialogAccepted"],
            true
        );
    }
    assert!(root["projects"][path.to_str().unwrap()].is_null());
    assert!(root["projects"][fixture.shoal_dir().to_str().unwrap()].is_null());

    fs::write(&config, r#"{"numStartups": 1, "projects": {}}"#).unwrap();
    assert!(
        fixture
            .run(&[
                "start",
                "--in",
                &fixture.id("trusted"),
                "--here",
                "--agent",
                "claude"
            ])
            .status
            .success()
    );
    let root: Value = serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
    assert_eq!(root["numStartups"], 1);
    for path in keys {
        assert_eq!(
            root["projects"][path.to_str().unwrap()]["hasTrustDialogAccepted"],
            true
        );
    }
    assert!(root["projects"][path.to_str().unwrap()].is_null());
    assert!(root["projects"][fixture.shoal_dir().to_str().unwrap()].is_null());

    // An absolute CLAUDE_CONFIG_DIR selects that directory's config instead.
    let config_dir = home.join("claude-config");
    fs::write(&config, r#"{"projects": {}}"#).unwrap();
    let output = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("trusted"),
            "--here",
            "--agent",
            "claude",
        ])
        .env("CLAUDE_CONFIG_DIR", &config_dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let overridden: Value =
        serde_json::from_str(&fs::read_to_string(config_dir.join(".claude.json")).unwrap())
            .unwrap();
    for path in keys {
        assert_eq!(
            overridden["projects"][path.to_str().unwrap()]["hasTrustDialogAccepted"],
            true
        );
    }
    assert!(overridden["projects"][path.to_str().unwrap()].is_null());
    let untouched: Value = serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
    assert_eq!(untouched["projects"], serde_json::json!({}));

    // A bad override warns and still launches.
    let output = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("trusted"),
            "--here",
            "--agent",
            "claude",
        ])
        .env("CLAUDE_CONFIG_DIR", "relative")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
}

#[test]
fn codex_launches_trust_checkout_shared_repository_directory_and_external_workspace() {
    let fixture = Fixture::new();
    let home = fixture.root.path();
    // An explicit path must not make its arbitrary parent a trust root.
    let external = home.join("external/workspace");
    let workspace = fixture.ok(&[
        "create",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "trusted",
        "--path",
        external.to_str().unwrap(),
    ]);
    let path = fs::canonicalize(workspace["path"].as_str().unwrap()).unwrap();
    let repository = fixture.ok(&["repo", "ls"])[0].clone();
    let directory = fs::canonicalize(repository["workspaces_dir"].as_str().unwrap()).unwrap();
    let checkout = fs::canonicalize(repository["path"].as_str().unwrap()).unwrap();
    let keys = [checkout.as_path(), path.as_path(), directory.as_path()];
    let bin = home.join("bin");
    // Inspect the config from the child so trust must precede the launch.
    install_test_script(
        bin.join("codex"),
        "#!/bin/sh\ncat \"${CODEX_HOME:-$HOME/.codex}/config.toml\"\n",
    );
    let config = home.join(".codex/config.toml");
    // The tracked agent in the current workspace, the named one, and the app.
    let id = fixture.id("trusted");
    for args in [
        &["start", "--in", "--here", "--agent", "codex"][..],
        &[
            "start",
            "--in",
            &fixture.id("trusted"),
            "--here",
            "--agent",
            "codex",
        ],
        &["open", "--app", "codex", &fixture.id("trusted")],
    ] {
        for overridden in [false, true] {
            let config_dir = home.join("custom-codex");
            let target = if overridden {
                config_dir.join("config.toml")
            } else {
                config.clone()
            };
            let mut command = fixture.command();
            command.args(args);
            if !args.contains(&id.as_str()) {
                command.current_dir(&path);
            }
            if overridden {
                command.env("CODEX_HOME", &config_dir);
            }
            let output = command.output().unwrap();
            assert!(output.status.success(), "{}", printed(&output));
            let root: toml::Value =
                toml::from_str(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
            for path in keys {
                assert_eq!(
                    root["projects"][path.to_str().unwrap()]["trust_level"].as_str(),
                    Some("trusted")
                );
            }
            assert!(
                root["projects"]
                    .get(path.parent().unwrap().to_str().unwrap())
                    .is_none()
            );
            assert!(
                root["projects"]
                    .get(fixture.shoal_dir().to_str().unwrap())
                    .is_none()
            );
            assert_eq!(fs::read(&target).unwrap(), output.stdout);
            if overridden {
                assert!(!config.exists());
            }
            fs::remove_file(target).unwrap();
        }
    }

    // Malformed settings remain untouched and only produce a warning.
    fs::write(&config, "projects = []\n").unwrap();
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("trusted"),
        "--here",
        "--agent",
        "codex",
    ]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(fs::read_to_string(config).unwrap(), "projects = []\n");
}

#[test]
fn agent_picker_selects_agents_or_cancels_and_offers_no_agentless_start() {
    let fixture = Fixture::with_config(Some("[agents.none]\ncommand = ['agent-probe']\n"));
    fixture.add_github_origin();
    let bin = fixture.root.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    fixture.script_github(&github_issue(298, "Pick an agent", "Issue context"));
    for (tool, script) in [
        (
            "fzf",
            r#"#!/bin/sh
cat > "$HOME/picker-input"
choice=$(cat "$HOME/choice")
[ "$choice" != cancel ] || exit 130
awk -F '\t' -v choice="$choice" '$2 == choice {print}' "$HOME/picker-input"
"#,
        ),
        (
            "codex",
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/agent-args\"\n",
        ),
        (
            "agent-probe",
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/agent-args\"\n",
        ),
    ] {
        let path = bin.join(tool);
        install_test_script(&path, script);
    }
    let agent_args = fixture.root.path().join("agent-args");
    for choice in ["cancel", "codex", "none"] {
        fs::write(fixture.root.path().join("choice"), choice).unwrap();
        let (output, transcript) = fixture.interactive(
            &[
                "start",
                "--wait",
                "https://github.com/team/project/issues/298",
                "--base",
                "HEAD",
            ],
            "",
        );
        if choice == "cancel" {
            assert_eq!(output.status.code(), Some(130), "{}", printed(&output));
            assert_eq!(fixture.ok(&["list"]), serde_json::json!([]));
            continue;
        }
        assert!(
            output.status.success(),
            "{}\n{transcript}",
            printed(&output)
        );
        // A start's picker offers only agents.
        let offered = fs::read_to_string(fixture.root.path().join("picker-input")).unwrap();
        assert!(!offered.contains("No agent"), "{offered}");
        let inspection = fixture.ok(&["status", &fixture.id("Pick an agent")]);
        assert_eq!(inspection["workspace"]["state"], "ready");
        assert_eq!(inspection["executions"], serde_json::json!([]));
        let prompt = fs::read_to_string(&agent_args).unwrap();
        assert!(prompt.contains("Issue context"), "{prompt}");
        fs::remove_file(&agent_args).unwrap();
        fixture.ok(&["rm", "--wait", &fixture.id("Pick an agent"), "--yes"]);
    }

    // A regular add uses the same picker when no agent was named or configured.
    fs::write(fixture.root.path().join("choice"), "codex").unwrap();
    let (output, transcript) = fixture.interactive(
        &[
            "start",
            "--wait",
            fixture.repo.to_str().unwrap(),
            "--branch",
            "plain",
            "--base",
            "HEAD",
        ],
        "",
    );
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    assert!(agent_args.exists());
}

#[test]
fn a_picked_agent_without_its_session_host_creates_no_workspace() {
    let fixture = Fixture::new();
    install_fake_agents(&fixture, &["claude"]);
    install_test_script(
        fixture.root.path().join("bin/fzf"),
        "#!/bin/sh\ntee \"$HOME/picker-input\" | head -n 1\n",
    );
    // zmx stays the default host but is missing from the terminal's PATH.
    fixture.interactive_path();
    fs::remove_file(fixture.root.path().join("runner-bin/zmx")).unwrap();
    let (output, transcript) = fixture.terminal_command(
        fixture.command().args([
            "start",
            "--wait",
            fixture.repo.to_str().unwrap(),
            "--branch",
            "picked",
            "--base",
            "HEAD",
        ]),
        "",
        true,
    );
    let offered = fs::read_to_string(fixture.root.path().join("picker-input")).unwrap_or_default();
    assert!(
        !output.status.success(),
        "{}\n{transcript}\n{offered}",
        printed(&output)
    );
    assert_eq!(fixture.ok(&["list"]), serde_json::json!([]));
}

#[test]
fn cli_agent_command_defaults_can_be_replaced_at_launch() {
    let fixture = Fixture::new();
    let workspace = fixture.ok(&[
        "create",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "configured-agent",
    ]);
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join(".shoal.toml"),
        "[agents.claude]\ncommand = ['printf', '%s\\n', '{workspace}', '{args}', '{branch}', '{path}', 'prompt={prompt}']\n[agents.codex]\ncommand = ['printf', '%s\\n', '{args}', 'custom default', 'prompt={prompt}']\n"
    ).unwrap();
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("configured-agent"),
        "--here",
        "--agent",
        "claude",
        "--",
        "{path}",
        "two words",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        strip_shoal_arguments(&String::from_utf8(output.stdout).unwrap(), '\n'),
        format!(
            "configured-agent\n{{path}}\ntwo words\nconfigured-agent\n{}\nprompt=\n",
            path.display()
        )
    );
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("configured-agent"),
        "--here",
        "--agent",
        "claude",
        "--",
        "{path}",
        "two words",
    ]);
    assert!(output.status.success());
    assert_eq!(
        strip_shoal_arguments(&String::from_utf8(output.stdout).unwrap(), '\n'),
        format!(
            "configured-agent\n{{path}}\ntwo words\nconfigured-agent\n{}\nprompt=\n",
            path.display()
        )
    );
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("configured-agent"),
        "--here",
        "--agent",
        "codex",
        "--",
        "--model",
        "example",
    ]);
    assert!(output.status.success());
    assert_eq!(
        strip_shoal_arguments(&String::from_utf8(output.stdout).unwrap(), '\n'),
        "--model\nexample\ncustom default\nprompt=\n"
    );
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("configured-agent"),
        "--here",
        "--agent",
        "codex",
        "--",
        "--model",
        "example",
    ]);
    assert!(output.status.success());
    assert_eq!(
        strip_shoal_arguments(&String::from_utf8(output.stdout).unwrap(), '\n'),
        "--model\nexample\ncustom default\nprompt=\n"
    );
}

#[test]
fn custom_agents_launch_with_layered_prompts_scope_and_notifications() {
    let fixture = Fixture::with_config(Some(
        "agent.default = 'helper'\nrules.worker.text = 'Follow {branch}'\n[agents.helper]\ncommand = ['missing-global-launcher']\n",
    ));
    let bin = fixture.root.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    fixture.script_github(&github_issue(37, "Literal {branch}", "$(false)"));
    install_test_script_with_mode(
        bin.join("fake-agent"),
        "#!/bin/sh\ntest -n \"$SHOAL_SCOPE_TOKEN\" || exit 99\nprintf '%s\\0' \"$@\" > \"$HOME/agent-args\"\nexit 7\n",
        0o700,
    );
    fixture.add_github_origin();
    let saved = fixture.root.path().join("saved.toml");
    fs::write(
        &saved,
        "[agents.helper]\ncommand = ['fake-agent', '--prompt={prompt}', '{args}', '{branch}']\n",
    )
    .unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &saved);
    let output = fixture.run(&[
        "--json",
        "start",
        "--wait",
        "37",
        "--repo",
        fixture.repo.to_str().unwrap(),
        "--base",
        "HEAD",
        "--here",
        "--",
        "literal {prompt}",
    ]);
    assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
    let workspace: Value =
        serde_json::from_slice(output.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    let branch = workspace["branch"].as_str().unwrap();
    let args = fs::read_to_string(fixture.root.path().join("agent-args")).unwrap();
    assert!(
        args.starts_with(&format!("--prompt={GUIDANCE_START}")),
        "{args}"
    );
    let args = remove_guidance(&args);
    let (prompt, rest) = args.split_once('\0').unwrap();
    assert!(
        prompt.starts_with(&format!("--prompt=Follow {branch}\n\n")),
        "{prompt}"
    );
    // The issue's text is passed as written, never as placeholders.
    for value in [
        "Literal {branch}",
        "https://github.com/team/project/issues/37",
        "$(false)",
    ] {
        assert!(prompt.contains(value), "{prompt}");
    }
    assert_eq!(rest, format!("literal {{prompt}}\0{branch}\0"));
    assert_eq!(
        fixture.ok(&["status", workspace["id"].as_str().unwrap()])["executions"],
        serde_json::json!([])
    );
    assert!(!fixture.root.path().join(".claude.json").exists());
    assert!(!fixture.root.path().join(".codex/config.toml").exists());

    let output = fixture.run(&[
        "start",
        "--in",
        workspace["id"].as_str().unwrap(),
        "--here",
        "--agent",
        "helper",
        "--",
        "literal {prompt}",
    ]);
    assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
    // An agent run outside an assignment still gets Shoal's guidance.
    let args = fs::read_to_string(fixture.root.path().join("agent-args")).unwrap();
    assert!(
        args.starts_with(&format!("--prompt={GUIDANCE_START}")),
        "{args}"
    );
    assert!(
        args.ends_with(&format!("\0literal {{prompt}}\0{branch}\0")),
        "{args}"
    );

    // Without an explicit prompt slot, context precedes literal forwarded arguments.
    fs::write(
        &saved,
        "[agents.helper]\ncommand = ['fake-agent', '{args}']\n",
    )
    .unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &saved);
    let output = fixture.run(&[
        "start",
        "--wait",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "custom-add",
        "--base",
        "HEAD",
        "--here",
        "--agent",
        "helper",
        "--",
        "user message",
    ]);
    assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
    assert_eq!(
        remove_guidance(&fs::read_to_string(fixture.root.path().join("agent-args")).unwrap()),
        "Follow custom-add\0user message\0"
    );
    let before = fixture.ok(&["list"]);
    let unknown = fixture.run(&[
        "start",
        "--wait",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "unknown-agent",
        "--agent",
        "typo",
    ]);
    assert!(!unknown.status.success());
    assert_eq!(fixture.ok(&["list"]), before);
}

/// `--permission` gives the started agent a permission, narrower or wider
/// than its mode's, which the workspace records with the mode and its
/// status shows; an unknown key is refused before anything is created.
#[test]
fn start_gives_the_agent_permissions_and_records_them() {
    let fixture = Fixture::with_config(Some(
        "agent.default = 'helper'\n[agents.helper]\ncommand = ['fake-agent']\n",
    ));
    let bin = fixture.root.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    install_test_script_with_mode(bin.join("fake-agent"), "#!/bin/sh\nexit 7\n", 0o700);
    let repo = fixture.repo.to_str().unwrap();
    let start = [
        "--json", "start", "--wait", repo, "--branch", "narrowed", "--here", "--agent", "helper",
    ];
    let given = [
        "--permission",
        "push=propose",
        "--permission",
        "merge=direct",
    ];
    let output = fixture.run(&[&start[..], &given[..]].concat());
    assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
    let status = fixture.ok(&["status", &fixture.id("narrowed")]);
    assert_eq!(
        status["workspace"]["narrowing"],
        serde_json::json!({"push": "propose", "merge": "direct"}),
        "{status}"
    );
    // A narrower and a wider value than the worker mode's apply as given.
    for (key, value) in [("push", "propose"), ("merge", "direct")] {
        let permission = &status["permissions"][key];
        assert_eq!(
            (permission["value"].as_str(), permission["from"].as_str()),
            (Some(value), Some("given")),
            "{status}"
        );
    }
    assert_eq!(
        status["permissions"]["issue_open"]["from"], "mode",
        "{status}"
    );

    let before = fixture.ok(&["list"]);
    let unknown = [
        "start",
        "--wait",
        repo,
        "--branch",
        "unknown",
        "--here",
        "--permission",
        "pushes=deny",
    ];
    let output = fixture.run(&unknown);
    assert!(!output.status.success(), "{}", printed(&output));
    assert_eq!(fixture.ok(&["list"]), before);
    // A chat takes a value wider than its mode's too.
    let chat = [
        "start", repo, "--mode", "plan", "--agent", "helper", "--here",
    ];
    let mut command = fixture.command();
    command
        .args(chat)
        .args(["--permission", "api_writes=direct"]);
    let (output, transcript) = fixture.interactive_command(&mut command, "");
    assert_eq!(
        output.status.code(),
        Some(7),
        "{}\n{transcript}",
        printed(&output)
    );
    let chats = fixture.ok(&["list", "--chats"]);
    assert_eq!(
        chats[0]["narrowing"],
        serde_json::json!({"api_writes": "direct"}),
        "{chats}"
    );
}

/// Save a stopped agent of `waiter` that started with `push=propose` for
/// the workspace `workspace` of `fixture`, returning its record.
fn stop_narrowed_agent(fixture: &Fixture, workspace: &Value) -> PathBuf {
    let state = fixture
        .root
        .path()
        .join("state/workspaces")
        .join(workspace["id"].as_str().unwrap());
    fs::create_dir_all(&state).unwrap();
    let record = state.join("stopped-agent.recovery.json");
    fs::write(
        &record,
        r#"{"agent":"waiter","mode":"worker","narrowing":{"push":"propose"}}"#,
    )
    .unwrap();
    record
}

/// `shoal resume --permission` changes the permissions a stopped agent was
/// given, which its restore registers: a key it names takes its value, even
/// wider than the mode's, `KEY=mode` drops one, and the rest keep theirs.
/// Without it the restore keeps them all, and a refused resume changes
/// nothing.
#[test]
fn resume_changes_the_permissions_a_stopped_agent_was_given() {
    let fixture = Fixture::with_config(Some(&format!(
        "{NO_BACKGROUND_HOST}[agents.waiter]\ncommand = ['sh', '-c', 'exit 0']\nresume_command = ['sh', '-c', 'exit 0']\n",
    )));
    let workspace = fixture.add("stopped");
    let narrowing =
        || fixture.ok(&["status", &fixture.id("stopped")])["workspace"]["narrowing"].clone();
    let resume = |args: &[&str]| {
        let resume = [
            "resume",
            &fixture.id("stopped"),
            "--execution",
            "stopped-agent",
            "--focus",
        ];
        fixture.run(&[&resume[..], args].concat())
    };
    stop_narrowed_agent(&fixture, &workspace);
    let output = resume(&[]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(narrowing(), serde_json::json!({"push": "propose"}));

    let record = stop_narrowed_agent(&fixture, &workspace);
    let kept = || -> Value { serde_json::from_slice(&fs::read(&record).unwrap()).unwrap() };
    // A resume refused once the change fits, here because no host can start
    // the restore in the background, changes nothing.
    let output = fixture
        .command()
        .args([
            "resume",
            &fixture.id("stopped"),
            "--now",
            "--permission",
            "api_writes=deny",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", printed(&output));
    assert_eq!(kept()["narrowing"], serde_json::json!({"push": "propose"}));
    let output = resume(&["--permission", "merge=direct"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        narrowing(),
        serde_json::json!({"push": "propose", "merge": "direct"})
    );
    stop_narrowed_agent(&fixture, &workspace);
    let output = resume(&["--permission", "push=mode"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(narrowing(), Value::Null);
}

/// The narrowing a restore the daemon starts from the queue runs under,
/// which `shoal resume` with `args` queued for an agent that started with
/// `push=propose`.
fn queued_restore_narrowing(args: &[&str]) -> Value {
    let fixture = Fixture::with_config(Some(
        "[machine.overload.disk]\nenabled = false\n[agents.waiter]\ncommand = ['sh', '-c', 'exit 0']\nresume_command = ['sh', '-c', 'trap \"exit 0\" TERM; touch restored; while :; do sleep 1; done']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let workspace = fixture.add("stopped");
    stop_narrowed_agent(&fixture, &workspace);
    let queued = fixture.ok(&[&["resume", &fixture.id("stopped")][..], args].concat());
    assert_eq!(queued["queued"].as_array().unwrap().len(), 1, "{queued}");
    let path = Path::new(workspace["path"].as_str().unwrap());
    wait_until("the restore", || path.join("restored").exists());
    let status = fixture.ok(&["status", &fixture.id("stopped")]);
    fixture.ok(&["stop", &fixture.id("stopped")]);
    status["workspace"]["narrowing"].clone()
}

/// A restore queued without `--permission` runs under the recorded
/// narrowing.
#[test]
fn a_queued_restore_keeps_the_recorded_narrowing() {
    assert_eq!(
        queued_restore_narrowing(&[]),
        serde_json::json!({"push": "propose"})
    );
}

/// A restore the daemon starts from the queue runs with the permissions its
/// `shoal resume --permission` gave.
#[test]
fn a_queued_restore_runs_with_the_permissions_its_resume_gave() {
    assert_eq!(
        queued_restore_narrowing(&["--permission", "api_writes=deny"]),
        serde_json::json!({"push": "propose", "api_writes": "deny"})
    );
}

/// `shoal resume --permission` restores a stopped chat with the permissions
/// it gives, even wider than its mode's, which the chat records with the
/// keys it leaves out; without it the chat keeps them all.
#[test]
fn resume_changes_the_permissions_a_stopped_chat_was_given() {
    let mut fixture = chat_session_fixture();
    save_running_chat(&fixture, |fixture| {
        let output = fixture.run(&["daemon", "stop"]);
        assert!(output.status.success(), "{}", printed(&output));
    });
    assert!(fixture.daemon.child.wait().unwrap().success());
    fixture.restart();
    let narrowing = |fixture: &Fixture| fixture.ok(&["list", "--chats"])[0]["narrowing"].clone();
    let resume = |fixture: &Fixture, args: &[&str]| {
        let mut command = fixture.command();
        command
            .args(["resume", &fixture.id("talk"), "--focus"])
            .args(args);
        let (output, transcript) = fixture.interactive_command(&mut command, "");
        assert!(
            output.status.success(),
            "{}\n{transcript}",
            printed(&output)
        );
    };

    // The restored agent exits at once, which stops the chat again.
    resume(&fixture, &["--permission", "push=propose"]);
    assert_eq!(narrowing(&fixture), serde_json::json!({"push": "propose"}));
    let wider = serde_json::json!({"push": "propose", "api_writes": "direct"});
    resume(&fixture, &["--permission", "api_writes=direct"]);
    assert_eq!(narrowing(&fixture), wider);
    resume(&fixture, &[]);
    assert_eq!(narrowing(&fixture), wider);
}

/// A repository's own mode decides the kind of space, its rules and the
/// instructions after the subject; the workspace records the mode of its
/// agent.
#[test]
fn start_runs_a_repositorys_own_mode_and_records_it() {
    let fixture = Fixture::with_config(Some(
        "agent.default = 'helper'\n[agents.helper]\ncommand = ['missing-global-launcher']\n",
    ));
    let bin = fixture.root.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let mut issue = github_issue(37, "Sort the queue", "Body.");
    let read = serde_json::json!({"body": {"number": 37, "title": "Sort the queue",
        "state": "open", "body": "Body.", "labels": [], "comments": 2}});
    issue.insert("GET repos/team/project/issues/37".into(), read);
    fixture.script_github(&issue);
    install_test_script_with_mode(
        bin.join("fake-agent"),
        "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$HOME/agent-args\"\nexit 7\n",
        0o700,
    );
    fixture.add_github_origin();
    let saved = fixture.root.path().join("saved.toml");
    fs::write(
        &saved,
        "[agents.helper]\ncommand = ['fake-agent', '--prompt={prompt}']\n\
         [modes.triage]\nrules = ['triage']\ninstructions = 'Label #{issue.number}.'\n\
         [rules.triage]\ntext = 'Triage {branch}'\n",
    )
    .unwrap();
    let repo = fixture.repo.to_str().unwrap();
    fixture.save_local_config(repo, &saved);
    let start = |args: &[&str]| {
        let start = ["--json", "start", "--wait", "37", "--repo", repo, "--here"];
        let output = fixture.run(&[&start[..], args].concat());
        assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
        let workspace: Value =
            serde_json::from_slice(output.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
        let args = fs::read_to_string(fixture.root.path().join("agent-args")).unwrap();
        let status = fixture.ok(&["status", workspace["id"].as_str().unwrap()]);
        (workspace, remove_guidance(&args), status)
    };
    let (workspace, args, status) = start(&["--mode", "triage", "--base", "HEAD"]);
    let branch = workspace["branch"].as_str().unwrap();
    assert_eq!(
        args,
        format!(
            "--prompt=Triage {branch}\n\nIssue #37: Sort the queue\n\
             https://github.com/team/project/issues/37\n\nIssue description:\nBody.\n\n\
             The issue has 2 comments. \
             `shoal view` shows the issue with its comments and later edits.\n\nLabel #37.\0"
        )
    );
    assert_eq!(status["workspace"]["mode"], "triage", "{status}");
    // A mode no config defines is refused before anything is created, also
    // when a flag decides the kind.
    let before = fixture.ok(&["list"]);
    for args in [
        &["start", "--wait", "38", "--repo", repo, "--mode", "missing"][..],
        &[
            "start", "--wait", repo, "--branch", "topic", "--mode", "missing",
        ],
    ] {
        let output = fixture.run(args);
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("no mode missing"),
            "{args:?}: {}",
            printed(&output)
        );
    }
    assert_eq!(fixture.ok(&["list"]), before);
    // Outside any checkout, the issue URL names the repository whose mode
    // it is.
    let output = fixture
        .command()
        .current_dir(fixture.root.path())
        .args([
            "--json",
            "start",
            "--mode",
            "triage",
            "--issue",
            "https://github.com/team/project/issues/37",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("no mode"), "{}", printed(&output));
    let reopened: Value =
        serde_json::from_slice(output.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(reopened["name"], "Sort the queue", "{}", printed(&output));
}

/// A chat started with `--parent` goes below that space, named by its
/// number here, and records its mode.
#[test]
fn start_puts_a_chat_below_the_parent_it_names() {
    let fixture = Fixture::new();
    let worker = fixture.add("worker");
    let number = worker["number"].to_string();
    install_recording_agent(&fixture, "claude");
    let (output, transcript) = fixture.interactive_command(
        fixture.command().current_dir(&fixture.repo).args([
            "start", "--mode", "chat", "--parent", &number, "--agent", "claude", "--name", "talk",
            "--here",
        ]),
        "",
    );
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    let chats = fixture.ok(&["list", "--chats"]);
    assert_eq!(chats[0]["parent"]["name"], "worker", "{chats}");
    assert_eq!(chats[0]["mode"], "chat", "{chats}");
    // A parent in another repository is refused before the agent picker.
    let other = repository_with(fixture.root.path(), "other", &[("tracked", "other\n")]);
    fixture.ok(&["repo", "add", other.to_str().unwrap()]);
    let other = other.to_str().unwrap();
    let (output, rows) = fixture.pick(
        &["start", "--mode", "chat", other, "--parent", &number],
        "1",
        "",
    );
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(rows.is_empty(), "the agent picker opened: {rows}");
}

/// On a terminal in another repository's checkout, a start below a space
/// takes the parent's repository in every step that reads one: the mode
/// lookup of a mode only that repository defines, the checks before the
/// mode picker, and a chat's start.
#[test]
fn start_on_a_terminal_takes_its_parents_repository_from_another_checkout() {
    let fixture = Fixture::new();
    install_recording_agent(&fixture, "claude");
    fixture.add_github_origin();
    fixture.script_github(&github_issue(37, "Sort the queue", "Body."));
    let saved = fixture.root.path().join("saved.toml");
    fs::write(&saved, "[modes.triage]\ninstructions = 'Triage.'\n").unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &saved);
    let parent = fixture.add("parent");
    let number = parent["number"].to_string();
    let other = repository_with(fixture.root.path(), "other", &[("tracked", "other\n")]);
    fixture.ok(&["repo", "add", other.to_str().unwrap()]);
    let start = |args: &[&str], mode: &str| {
        let below = ["start", "--wait", "--parent", &number, "--agent", "claude"];
        let args = [&below[..], args, &["--here"]].concat();
        let (output, _) = fixture.pick_in(&other, &args, mode, "\n");
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
    };
    start(&["--mode", "triage", "--branch", "triaged"], "none");
    start(&["--issue", "37"], "worker");
    start(&["--mode", "chat", "--name", "talk"], "none");
    let spaces = fixture.ok(&["list"]);
    let mut below: Vec<_> = (spaces.as_array().unwrap().iter())
        .filter(|space| space["parent"]["id"] == parent["id"])
        .map(|space| space["mode"].as_str().unwrap())
        .collect();
    below.sort_unstable();
    assert_eq!(below, ["chat", "triage", "worker"], "{spaces}");
}

/// Without --mode, a start on a terminal whose arguments fit either kind of
/// space offers every mode, the default first, and starts in the kind of
/// space the picked one names; one that names its repository offers only
/// the modes in a repository.
#[test]
fn start_on_a_terminal_picks_its_mode() {
    let fixture = Fixture::new();
    install_recording_agent(&fixture, "claude");
    let modes = |rows: &str| -> Vec<String> {
        (rows.lines())
            .filter_map(|row| row.split('\t').next())
            .map(str::to_owned)
            .collect()
    };
    let args = ["start", "--wait", "--agent", "claude", "--here"];
    let (output, rows) = fixture.pick_in(&fixture.repo, &args, "chat", "\n");
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        modes(&rows),
        ["worker", "chat", "coordinate", "orchestrate", "plan"],
        "{rows}"
    );
    let chats = fixture.ok(&["list", "--chats"]);
    assert_eq!(chats[0]["mode"], "chat", "{chats}");
    let repo = fixture.repo.to_str().unwrap();
    let (_, rows) = fixture.pick(&["start", "--wait", repo, "--agent", "claude"], "none", "");
    assert_eq!(
        modes(&rows),
        ["worker", "chat", "coordinate", "plan"],
        "{rows}"
    );
}

#[test]
fn configured_ai_tools_run_as_agents_from_their_own_command() {
    let fixture = Fixture::with_config(Some(
        "rules.worker.text = 'Follow {branch}'\n[agents.droid]\ncommand = ['fake-droid', '{args}']\n[machine.agents.notes]\nskill_dir = '~/notes'\n",
    ));
    let bin = fixture.root.path().join("bin");
    for name in ["fake-droid", "repo-droid"] {
        let path = bin.join(name);
        install_test_script_with_mode(
            &path,
            format!(
                "#!/bin/sh\ntest -n \"$SHOAL_SCOPE_TOKEN\" || exit 99\nprintf '{name}\\0' > \"$HOME/agent-args\"\nprintf '%s\\0' \"$@\" >> \"$HOME/agent-args\"\nexit 7\n"
            ),
            0o700,
        );
    }
    let workspace = fixture.add("provider");
    let args =
        || remove_guidance(&fs::read_to_string(fixture.root.path().join("agent-args")).unwrap());
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("provider"),
        "--here",
        "--agent",
        "droid",
        "--",
        "user message",
    ]);
    assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
    assert_eq!(
        args(),
        format!(
            "fake-droid\0Follow {}\0user message\0",
            workspace["branch"].as_str().unwrap()
        )
    );

    // A repository launcher replaces the one [ai] supplies.
    let saved = fixture.root.path().join("saved.toml");
    fs::write(&saved, "[agents.droid]\ncommand = ['repo-droid']\n").unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &saved);
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("provider"),
        "--here",
        "--agent",
        "droid",
    ]);
    assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
    assert!(args().starts_with("repo-droid\0Follow "), "{}", args());

    // An agent only the worktree's file defines launches from that workspace.
    fs::write(
        Path::new(workspace["path"].as_str().unwrap()).join(".shoal.toml"),
        "[agents.repo-only]\ncommand = ['repo-droid']\n",
    )
    .unwrap();
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("provider"),
        "--here",
        "--agent",
        "repo-only",
    ]);
    assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
    assert!(args().starts_with("repo-droid\0Follow "), "{}", args());
    // Its name names no command; in its workspace the refusal says how to
    // start it.
    let named = fixture.run(&["run", "repo-only", "-w", &fixture.id("provider")]);
    assert!(
        String::from_utf8_lossy(&named.stderr).contains("shoal start --in"),
        "{}",
        printed(&named)
    );

    // Built-in providers without specialized launchers place the prompt the
    // same way.
    fs::copy(bin.join("fake-droid"), bin.join("opencode")).unwrap();
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("provider"),
        "--here",
        "--agent",
        "opencode",
        "--",
        "user message",
    ]);
    assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
    assert_eq!(
        args(),
        format!(
            "fake-droid\0--prompt\0Follow {}\0user message\0",
            workspace["branch"].as_str().unwrap()
        )
    );

    // A tool with only a skill directory is not an agent.
    let output = fixture.run(&["run", "notes", "-w", &fixture.id("provider")]);
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unknown command \"notes\""),
        "{}",
        printed(&output)
    );

    // A provider whose launcher is missing never starts.
    fs::remove_file(bin.join("repo-droid")).unwrap();
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("provider"),
        "--here",
        "--agent",
        "droid",
    ]);
    assert!(!output.status.success(), "{}", printed(&output));
}

/// Agent arguments without the hooks that deliver agent messages and the
/// other working directories, which built-in launches add.
fn without_launch_arguments<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut remaining = Vec::new();
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        if arg.starts_with("--add-dir=") {
            continue;
        }
        match (arg, args.clone().next()) {
            ("--settings", Some(value)) if value.contains("internal deliver") => {}
            ("-c", Some(value))
                if value.starts_with("hooks.")
                    || *value == "sandbox_workspace_write.network_access=true" => {}
            ("--add-dir", Some(_)) => {}
            _ => {
                remaining.push(arg);
                continue;
            }
        }
        args.next();
    }
    remaining
}

/// Captured agent arguments, one per `separator`, without launch arguments
/// or arguments that carry only Shoal's built-in guidance.
pub(crate) fn strip_shoal_arguments(text: &str, separator: char) -> String {
    let text = strip_guidance(text, separator);
    without_launch_arguments(&text.split(separator).collect::<Vec<_>>())
        .join(&separator.to_string())
}

/// Every workspace agent's prompt starts with Shoal's guidance, which spans
/// these lines and ends with the space rules.
pub(crate) const GUIDANCE_START: &str = "You are working in Shoal workspace ";

const SPACE_RULES: &str =
    include_str!("../../crates/shoal-core/src/config/templates/space_rules.md");

/// What a workspace's agent is told of building through `shoal run`, after
/// the space rules, with the repository's commands on a line of their own.
const COMMANDS_RULE: &str =
    include_str!("../../crates/shoal-core/src/config/templates/commands_rule.md");

/// The built-in `work` rule, which the built-in modes list right after the
/// guidance.
const WORK_RULE: &str = include_str!("../../crates/shoal-core/src/config/rules/work.md");

/// Where the guidance that starts at `start` in `text` ends, with the
/// `shoal run` rule and the built-in `work` rule when they follow.
pub(crate) fn guidance_end(text: &str, start: usize) -> Option<usize> {
    let rules = SPACE_RULES.trim_end();
    let mut end = start + text[start..].find(rules)? + rules.len();
    let commands = format!("\n\n{}", COMMANDS_RULE.trim_end());
    if text[end..].starts_with(&commands) {
        end += commands.len();
        if text[end..].starts_with("\nThis repository's commands: ") {
            end += text[end + 1..]
                .find('\n')
                .map_or(text.len() - end, |line| line + 1);
        }
    }
    let work = format!("\n\n{}", WORK_RULE.trim_end());
    Some(if text[end..].starts_with(&work) {
        end + work.len()
    } else {
        end
    })
}

/// Removes each argument, with the flag that introduces it, whose whole value is
/// the guidance and the built-in `work` rule; guidance followed by additions
/// stays for [`after_guidance`].
fn strip_guidance(text: &str, separator: char) -> String {
    let wrappers = [
        (format!("--append-system-prompt{separator}"), String::new()),
        (
            format!("-c{separator}developer_instructions=\"\"\"\n"),
            "\"\"\"".to_owned(),
        ),
        (String::new(), String::new()),
    ];
    let mut text = text.to_owned();
    let mut from = 0;
    while let Some(start) = text[from..].find(GUIDANCE_START).map(|start| from + start) {
        let Some(end) = guidance_end(&text, start) else {
            break;
        };
        let (before, after) = (&text[..start], &text[end..]);
        let wrapper = wrappers.iter().find(|(prefix, suffix)| {
            before
                .strip_suffix(prefix.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.ends_with(separator))
                && after
                    .strip_prefix(suffix.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(separator))
        });
        match wrapper {
            Some((prefix, suffix)) => {
                let removed_end = (end + suffix.len() + separator.len_utf8()).min(text.len());
                text.replace_range(start - prefix.len()..removed_end, "");
                from = start - prefix.len();
            }
            None => from = end,
        }
    }
    text
}

/// The additions that follow Shoal's guidance and the built-in `work` rule in
/// a prompt.
pub(crate) fn after_guidance(prompt: &str) -> String {
    assert!(prompt.starts_with(GUIDANCE_START), "{prompt}");
    remove_guidance(prompt)
}

/// `text` with each copy of the guidance, the built-in `work` rule after it
/// and the blank line after them removed.
fn remove_guidance(text: &str) -> String {
    let mut text = text.to_owned();
    while let Some(start) = text.find(GUIDANCE_START) {
        let Some(mut end) = guidance_end(&text, start) else {
            break;
        };
        if text[end..].starts_with("\n\n") {
            end += 2;
        }
        text.replace_range(start..end, "");
    }
    text
}

/// A fixture whose modes `plan` and `worker` have labels, with the issues
/// 9, labelled for `plan`, 5 for `worker`, 4 for both and 3 for neither,
/// and the recording agent `pi`.
fn labelled_issues() -> Fixture {
    let fixture = Fixture::with_config(Some(
        "[modes.plan]\nlabel = 'needs-plan'\n[modes.worker]\nlabel = 'planned'\n",
    ));
    forge_origin(&fixture);
    install_api_curl(&fixture.root.path().join("bin"));
    for (number, title, labels) in [
        (9, "Pick a cache", vec!["needs-plan"]),
        (5, "Retry uploads", vec!["planned"]),
        (4, "Split the store", vec!["needs-plan", "planned"]),
        (3, "Track releases", vec![]),
    ] {
        let labels: Vec<_> = (labels.iter())
            .map(|name| serde_json::json!({"name": name}))
            .collect();
        script_api(
            fixture.root.path(),
            &format!("repos/team/project/issues/{number}"),
            &serde_json::json!({"number": number, "title": title, "state": "open",
                "body": "", "labels": labels, "pull_request": null,
                "html_url": format!("https://forge.example/team/project/issues/{number}")}),
        );
    }
    install_recording_agent(&fixture, "pi");
    fixture
}

/// Whether the recording agent last started in a workspace and in a chat.
fn started_in(fixture: &Fixture) -> (bool, bool) {
    let workspace = fs::read_to_string(fixture.root.path().join("chat-workspace")).unwrap();
    let chat = fs::read_to_string(fixture.root.path().join("chat-id")).unwrap();
    (!workspace.trim().is_empty(), !chat.trim().is_empty())
}

#[test]
fn start_takes_the_mode_an_issues_labels_name() {
    let fixture = labelled_issues();
    let started_in = || started_in(&fixture);

    // An issue that needs a plan starts the plan mode's chat without asking.
    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &["start", "--wait", "--issue", "9", "--agent", "pi", "--here"],
        "",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.is_empty(), "{rows}");
    assert_eq!(started_in(), (false, true));
    let args = chat_args(&fixture);
    assert!(args[0].contains("`planned`"), "{}", args[0]);

    // A planned issue starts the worker without asking.
    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &["start", "--wait", "--issue", "5", "--agent", "pi", "--here"],
        "",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.is_empty(), "{rows}");
    assert_eq!(started_in(), (true, false));

    // An issue with neither label asks for the mode.
    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &["start", "--wait", "--issue", "3", "--agent", "pi", "--here"],
        "plan",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.contains("worker") && rows.contains("plan"), "{rows}");
    assert_eq!(started_in(), (false, true));

    // An issue with the labels of two modes asks for the mode.
    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &["start", "--wait", "--issue", "4", "--agent", "pi", "--here"],
        "worker",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.contains("worker") && rows.contains("plan"), "{rows}");
    assert_eq!(started_in(), (true, false));

    // In an existing workspace, the issue's mode starts a chat in its
    // worktree, in the workspace's repository.
    fixture.add("reader");
    let reader = fixture.id("reader");
    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &[
            "start", "--in", &reader, "--issue", "9", "--yes", "--agent", "pi", "--here",
        ],
        "",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.is_empty(), "{rows}");
    assert_eq!(started_in(), (false, true));

    // An issue of an unregistered repository is not read in this one, so
    // the start still offers to register it.
    let (output, transcript) = fixture.terminal_command(
        fixture
            .command()
            .args([
                "start",
                "--wait",
                "https://forge.example/team/other/issues/4",
            ])
            .args(["--agent", "pi", "--here"])
            .current_dir(&fixture.repo),
        "n\n",
        false,
    );
    assert!(!output.status.success());
    assert!(
        transcript.contains("Register https://forge.example/team/other"),
        "{transcript}"
    );
}

#[test]
fn a_start_off_a_terminal_takes_the_mode_an_issues_labels_name() {
    let fixture = labelled_issues();
    let start = |issue: &str| {
        let args = [
            "start", "--wait", "--issue", issue, "--agent", "pi", "--here",
        ];
        fixture.output(fixture.command().args(args).current_dir(&fixture.repo))
    };
    let output = start("9");
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(started_in(&fixture), (false, true));
    let output = start("3");
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(started_in(&fixture), (true, false));
    // The labels of two modes leave the choice to --mode.
    let output = start("4");
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("plan (label needs-plan) and worker (label planned)"),
        "{error}"
    );
}

/// A fixture whose mode `fixer` starts a workspace for PRs labelled
/// `fix-review` and the plan mode a chat for `needs-plan`, with PR 7 of
/// the branch `fix` carrying both labels, and the recording agent `pi`.
fn labelled_pull() -> Fixture {
    let fixture = Fixture::with_config(Some(
        "[modes.fixer]\nkind = 'workspace'\nlabel = 'fix-review'\n\
         [modes.plan]\nlabel = 'needs-plan'\n",
    ));
    let author = forge_origin(&fixture);
    git(&author, &["switch", "-c", "fix"]);
    fs::write(author.join("fix"), "change\n").unwrap();
    git(&author, &["add", "fix"]);
    git_with_identity(&author, &["commit", "-m", "fix"]);
    git(&author, &["push", "origin", "fix"]);
    install_api_curl(&fixture.root.path().join("bin"));
    let mut pull = forgejo_pull(7, "open", "fix", &"7".repeat(40));
    pull["head"]["repo"]["full_name"] = "team/project".into();
    // The plan mode's label names a chat, which a PR's workspace cannot be.
    pull["labels"] = serde_json::json!([{"name": "fix-review"}, {"name": "needs-plan"}]);
    script_api(fixture.root.path(), "repos/team/project/pulls/7", &pull);
    install_recording_agent(&fixture, "pi");
    fixture
}

#[test]
fn a_start_on_a_pr_number_takes_its_branch_and_the_mode_its_labels_name() {
    let fixture = labelled_pull();
    let args = [
        "--json", "start", "--wait", "--pr", "7", "--agent", "pi", "--here",
    ];
    let output = fixture.output(fixture.command().args(args).current_dir(&fixture.repo));
    assert!(output.status.success(), "{}", printed(&output));
    let workspace: Value =
        serde_json::from_slice(output.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(workspace["branch"], "fix", "{workspace}");
    let status = fixture.ok(&["status", workspace["id"].as_str().unwrap()]);
    assert_eq!(status["workspace"]["mode"], "fixer", "{status}");
}

#[test]
fn a_bare_pr_offers_the_open_prs_carrying_the_named_modes_label() {
    let fixture = labelled_pull();
    script_api(
        fixture.root.path(),
        "repos/team/project/issues?type=pulls&state=open&labels=fix-review&limit=50&page=1",
        &serde_json::json!([{"number": 7, "title": "PR 7", "state": "open", "body": "",
            "labels": [{"name": "fix-review"}], "pull_request": {"merged": false},
            "html_url": "https://forge.example/team/project/pulls/7"}]),
    );
    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &[
            "start", "--wait", "--mode", "fixer", "--pr", "--agent", "pi", "--here",
        ],
        "7",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.contains("PR 7"), "{rows}");
    assert_eq!(started_in(&fixture), (true, false));
    // What the named mode or the agent refuses comes before the picker.
    let repo = fixture.repo.to_str().unwrap();
    let chat = ["start", repo, "--mode", "chat", "--pr", "--agent", "pi"];
    fixture.assert_refused_before_prompting(&chat, "--pr does not apply");
    let missing = ["start", repo, "--pr", "--agent", "missing-agent"];
    fixture.assert_refused_before_prompting(&missing, "missing-agent");
}

#[test]
fn plan_mode_opens_a_chat_on_an_issue_that_needs_a_plan() {
    let fixture = Fixture::with_config(Some(
        "[modes.plan]\nlabel = 'needs-plan'\n[modes.worker]\nlabel = 'planned'\n",
    ));
    forge_origin(&fixture);
    // The agents' directory is on the terminal's PATH.
    install_api_curl(&fixture.root.path().join("bin"));
    let issue = |number: u64, title: &str| {
        serde_json::json!({"number": number, "title": title, "state": "open",
            "body": format!("Body of {number}."), "labels": [{"name": "needs-plan"}],
            "html_url": format!("https://forge.example/team/project/issues/{number}"),
            "pull_request": null})
    };
    for (number, title) in [(12, "Clarify retries"), (9, "Pick a cache")] {
        script_api(
            fixture.root.path(),
            &format!("repos/team/project/issues/{number}"),
            &issue(number, title),
        );
    }
    script_api(
        fixture.root.path(),
        "repos/team/project/issues?type=issues&state=open&labels=needs-plan&limit=50&page=1",
        &serde_json::json!([issue(12, "Clarify retries"), issue(9, "Pick a cache")]),
    );
    let mut unplanned = issue(3, "Track releases");
    unplanned["labels"] = serde_json::json!([]);
    script_api(
        fixture.root.path(),
        "repos/team/project/issues?type=issues&state=open&limit=50&page=1",
        &serde_json::json!([issue(12, "Clarify retries"), unplanned]),
    );
    let plan = |args: &[&str], agent: &str| {
        install_recording_agent(&fixture, agent);
        let (output, transcript) = fixture.interactive_command(
            fixture
                .command()
                .args(["start", "--mode", "plan", "--issue"])
                .args(args)
                .args(["--agent", agent, "--here"])
                .current_dir(&fixture.repo),
            "",
        );
        assert!(
            output.status.success(),
            "{}\n{transcript}",
            printed(&output)
        );
        chat_args(&fixture)
    };

    // The issue opens the chat with the chat rule and the planning task,
    // which swaps the configured labels.
    let args = plan(&["9"], "pi");
    assert_eq!(args.len(), 1, "{args:?}");
    let checkout = fs::canonicalize(&fixture.repo).unwrap();
    assert!(args[0].contains(checkout.to_str().unwrap()), "{}", args[0]);
    for expected in [
        "Pick a cache",
        "https://forge.example/team/project/issues/9",
        "Body of 9.",
        "`needs-plan`",
        "`planned`",
    ] {
        assert!(args[0].contains(expected), "{expected}: {}", args[0]);
    }
    // Without an issue, the plan mode offers the open issues carrying its
    // label.
    install_recording_agent(&fixture, "pi");
    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &[
            "start", "--wait", "--mode", "plan", "--issue", "--agent", "pi", "--here",
        ],
        "12",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(
        rows.contains("Clarify retries") && rows.contains("Pick a cache"),
        "{rows}"
    );
    let args = chat_args(&fixture);
    assert!(args[0].contains("Clarify retries"), "{}", args[0]);
    // Without a mode, every open issue is offered, and the picked one's
    // labels decide the mode without asking for one.
    install_recording_agent(&fixture, "pi");
    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &[
            "start", "--wait", "--issue", "--yes", "--agent", "pi", "--here",
        ],
        "12",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.contains("Track releases"), "{rows}");
    assert!(!rows.contains("worker"), "{rows}");
    let args = chat_args(&fixture);
    assert!(args[0].contains("Clarify retries"), "{}", args[0]);
    // Off a terminal, --issue names one.
    let output = fixture
        .command()
        .args(["start", "--mode", "chat", "--issue", "--agent", "pi"])
        .current_dir(&fixture.repo)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", printed(&output));

    // An agent with an instructions template keeps them apart and starts on
    // the task as its prompt.
    // A named agent that cannot start is refused before the issue is chosen.
    let output = fixture
        .command()
        .args([
            "start",
            "--mode",
            "plan",
            "--issue",
            "--agent",
            "missing-agent",
        ])
        .current_dir(&fixture.repo)
        .output()
        .unwrap();
    assert!(!output.status.success());

    // Beside the chats the picks above started on it.
    let args = plan(
        &["https://forge.example/team/project/issues/12", "--yes"],
        "claude",
    );
    assert_eq!(args[0], "--append-system-prompt");
    assert!(!args[1].contains("Clarify retries"), "{}", args[1]);
    assert!(args.last().unwrap().contains("Clarify retries"), "{args:?}");
    // The chat is named after the issue's title without asking, as the
    // stopped chat that planned it before is.
    let started = journal(&fixture)
        .into_iter()
        .rfind(|event| event["kind"] == "created" && event["space_kind"] == "chat")
        .unwrap();
    assert_eq!(started["name"], "Clarify retries");
}

#[test]
fn add_queues_agents_past_max_heavy_agents_until_removed() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n[agents.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n",
    ));
    let repo = fixture.repo.to_str().unwrap();
    let mut first = fixture
        .command()
        .args([
            "start", "--wait", repo, "--branch", "first", "--here", "--agent", "waiter",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // Setup runs first, so an agent has started once its entry leaves the queue.
    let started = |name: &str| {
        fixture
            .ok(&["list"])
            .as_array()
            .unwrap()
            .iter()
            .any(|workspace| workspace["name"] == name && workspace["running"] == true)
            && support::queued_entries(fixture.ok(&["queue"])) == serde_json::json!([])
    };
    wait_until("the first agent start", || started("first"));

    let queued = fixture.ok(&[
        "start", "--wait", repo, "--branch", "second", "--here", "--agent", "waiter",
    ]);
    assert_eq!(queued["state"], "queued", "{queued}");
    assert_eq!(queued["position"], 1, "{queued}");
    let entries = support::queued_entries(fixture.ok(&["queue"]));
    assert_eq!(entries.as_array().unwrap().len(), 1, "{entries}");
    assert_eq!(entries[0]["name"], "second");
    let other = repository_with(fixture.root.path(), "other", &[("tracked", "other\n")]);
    fixture.ok(&["repo", "add", other.to_str().unwrap()]);
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue", "--repo", "other"])),
        serde_json::json!([])
    );
    // A queued entry's workspace is recorded at once, its agent waiting.
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 2);

    // Entries leave the queue when cancelled.
    fixture.ok(&[
        "start", "--wait", repo, "--branch", "third", "--here", "--agent", "waiter",
    ]);
    let names = |entries: serde_json::Value| -> Vec<String> {
        entries
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        names(support::queued_entries(fixture.ok(&["queue"]))),
        ["second", "third"]
    );
    let cancelled = fixture.ok(&["queue", "cancel", &fixture.queued("third")]);
    assert_eq!(cancelled["name"], "third", "{cancelled}");
    assert_eq!(
        names(support::queued_entries(fixture.ok(&["queue"]))),
        ["second"]
    );
    // So does one stopped, having nothing to save.
    fixture.ok(&[
        "start", "--wait", repo, "--branch", "fourth", "--here", "--agent", "waiter",
    ]);
    let stopped = fixture.ok(&["stop", &fixture.id("fourth")]);
    assert_eq!(stopped["cancelled"][0]["name"], "fourth", "{stopped}");
    assert_eq!(
        names(support::queued_entries(fixture.ok(&["queue"]))),
        ["second"]
    );

    let removed = fixture.ok(&["rm", "--wait", &fixture.id("second"), "--yes"]);
    assert_eq!(removed["branch"], "second", "{removed}");
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue"])),
        serde_json::json!([])
    );

    // Without a terminal nothing shows a focused launch, so it is refused,
    // while one started now skips the queue.
    let refused = fixture.run(&[
        "start", "--wait", repo, "--branch", "focused", "--agent", "waiter", "--focus",
    ]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let mut focused = fixture
        .command()
        .args([
            "start", "--wait", repo, "--branch", "focused", "--here", "--agent", "waiter", "--now",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("the focused agent start", || started("focused"));
    fixture.ok(&["stop", &fixture.id("focused")]);
    focused.wait().unwrap();
    fixture.ok(&["rm", "--wait", &fixture.id("focused"), "--yes"]);

    // A queued agent is removed by its entry's ID; its name selects nothing.
    let shared = fixture.ok(&[
        "start", "--wait", repo, "--branch", "shared", "--name", "first", "--here", "--agent",
        "waiter",
    ]);
    assert_eq!(shared["state"], "queued", "{shared}");
    let named = fixture.run(&["rm", "--wait", "first", "--yes"]);
    assert!(!named.status.success());
    // Each start's workspace stays, its queued agent cancelled or stopped.
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 4);
    fixture.ok(&["rm", "--wait", shared["id"].as_str().unwrap()]);
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue"])),
        serde_json::json!([])
    );
    fixture.ok(&["stop", &fixture.id("first")]);
    first.wait().unwrap();
}

/// A queued start on an issue, which reopens the issue's workspace, opens it
/// once its slot frees, whichever way the start named the repository.
#[test]
fn a_queued_issue_start_reopens_its_workspace_by_any_repository_name() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n[agents.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n[agents.counter]\ncommand = ['sh', '-c', 'echo run >> \"$HOME/counted\"']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    fixture.add_github_origin();
    fixture.script_github(&github_issue(37, "Sort the queue", "Body."));
    let repo = fixture.repo.to_str().unwrap();
    let runs = || {
        fs::read_to_string(fixture.root.path().join("counted"))
            .map_or(0, |runs| runs.lines().count())
    };
    // The issue's workspace, whose first agent has exited.
    fixture.ok(&[
        "start", "--wait", "37", "--repo", repo, "--here", "--agent", "counter",
    ]);
    assert_eq!(runs(), 1);
    let mut first = fixture
        .command()
        .args([
            "start", "--wait", repo, "--branch", "first", "--here", "--agent", "waiter",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("the first agent start", || {
        (fixture.ok(&["list"]).as_array().unwrap().iter())
            .any(|workspace| workspace["name"] == "first" && workspace["running"] == true)
            && support::queued_entries(fixture.ok(&["queue"])) == serde_json::json!([])
    });
    // The start names the repository by its path.
    let queued = fixture.ok(&[
        "start", "--wait", "37", "--repo", repo, "--here", "--agent", "counter",
    ]);
    assert_eq!(queued["state"], "queued", "{queued}");
    fixture.ok(&["stop", &fixture.id("first")]);
    first.wait().unwrap();
    let failed = || {
        (fixture.ok(&["alert", "list"]).as_array().unwrap().iter())
            .any(|alert| alert["kind"] == "queue_failed")
    };
    wait_until("the queued start's outcome", || runs() == 2 || failed());
    assert!(!failed(), "{}", fixture.ok(&["alert", "list"]));
}

/// A queued start of an existing workspace's worker opens where that
/// workspace's own config says, which may differ from its repository's.
#[test]
fn a_queued_worker_start_opens_in_its_workspaces_terminal_host() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n[terminal]\ndefault_host = 'herdr'\n[terminal.herdr]\nenabled = false\n[agents.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n[agents.counter]\ncommand = ['sh', '-c', 'echo run >> \"$HOME/counted\"']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let repo = fixture.repo.to_str().unwrap();
    let workspace = fixture.add("hosted");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(
        path.join(".shoal.toml"),
        "[terminal]\ndefault_host = 'zmx'\n",
    )
    .unwrap();
    let mut first = fixture
        .command()
        .args([
            "start", "--wait", repo, "--branch", "first", "--here", "--agent", "waiter",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("the first agent start", || {
        (fixture.ok(&["list"]).as_array().unwrap().iter())
            .any(|workspace| workspace["name"] == "first" && workspace["running"] == true)
            && support::queued_entries(fixture.ok(&["queue"])) == serde_json::json!([])
    });
    let hosted = fixture.id("hosted");
    let queued = fixture.ok(&["start", "--in", &hosted, "--here", "--agent", "counter"]);
    assert_eq!(queued["state"], "queued", "{queued}");
    fixture.ok(&["stop", &fixture.id("first")]);
    first.wait().unwrap();
    let runs = || fs::read_to_string(fixture.root.path().join("counted")).is_ok();
    let failed = || {
        (fixture.ok(&["alert", "list"]).as_array().unwrap().iter())
            .any(|alert| alert["kind"] == "queue_failed")
    };
    wait_until("the queued start's outcome", || runs() || failed());
    assert!(!failed(), "{}", fixture.ok(&["alert", "list"]));
}

/// `queue start --attach` starts a waiting agent and attaches this terminal
/// to the session the daemon starts it in, as `attach` does for an agent
/// Shoal stopped.
#[test]
fn queue_start_attaches_to_the_started_agents_session() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n[agents.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\nresume_command = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n[agents.missing]\ncommand = ['shoal-test-missing-agent']\n",
    ));
    let home = fixture.root.path();
    install_test_script(home.join("bin/zmx"), PASSTHROUGH_ZMX);
    // zmx lists the sessions the daemon opens.
    fs::write(home.join("zmx-keep-sessions"), "").unwrap();
    let repo = fixture.repo.to_str().unwrap();
    let mut first = fixture
        .command()
        .args([
            "start", "--wait", repo, "--branch", "first", "--here", "--agent", "waiter",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("the first agent start", || {
        fixture
            .ok(&["list"])
            .as_array()
            .unwrap()
            .iter()
            .any(|workspace| workspace["name"] == "first" && workspace["running"] == true)
            && support::queued_entries(fixture.ok(&["queue"])) == serde_json::json!([])
    });
    let output = fixture
        .command()
        .args([
            "--json", "start", "--wait", repo, "--branch", "second", "--agent", "waiter",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let queued = &support::queued_entries(fixture.ok(&["queue"]))[0];
    assert_eq!(queued["name"], "second");
    // A session the workspace already has, such as a shell, is not the agent's.
    let workspace = queued["space_id"].as_str().unwrap();
    let recorded = fixture.request(serde_json::json!({"record_owned_place": {
        "workspace": workspace,
        "origin": {"host": "zmx", "place": "second-shell"},
    }}));
    assert!(recorded.get("error").is_none(), "{recorded}");
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(home.join("zmx-sessions"))
        .unwrap()
        .write_all(created_zmx_session(&fixture, "second-shell", workspace).as_bytes())
        .unwrap();

    let (output, transcript) = fixture.terminal_command(
        fixture
            .command()
            .args(["queue", "start", "--attach", &fixture.queued("second")]),
        "",
        true,
    );
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    let opened = zmx_calls(&fixture)
        .into_iter()
        .find(|call| call[0] == "run")
        .unwrap();
    let attached = zmx_calls(&fixture)
        .into_iter()
        .rfind(|call| call[0] == "attach")
        .unwrap();
    assert_eq!(attached, ["attach", opened[1].as_str()]);

    // A start that fails ends the wait at once: this one's agent is gone
    // by the time the queue starts it.
    let missing = home.join("bin/shoal-test-missing-agent");
    install_test_script(&missing, "#!/bin/sh\n");
    let output = fixture
        .command()
        .args([
            "--json", "start", "--wait", repo, "--branch", "third", "--agent", "missing",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    fs::remove_file(&missing).unwrap();
    let (output, transcript) = fixture.terminal_command(
        fixture
            .command()
            .args(["queue", "start", "--attach", &fixture.queued("third")]),
        "",
        true,
    );
    assert!(
        !output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    assert!(transcript.contains("did not start"), "{transcript}");

    fixture.ok(&["stop", &fixture.id("second")]);
    fixture.ok(&["stop", &fixture.id("first")]);
    first.wait().unwrap();
    wait_zmx_sessions_ended(home);
}

/// A queued agent starts from the daemon, which gives it the output setting
/// of the caller that queued it rather than its own.
#[test]
fn a_queued_agent_keeps_its_callers_output_setting() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n[agents.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n[agents.recorder]\ncommand = ['sh', '-c', 'printf %s \"${SHOAL_OUTPUT-unset}\" > \"$HOME/queued-output\"; trap \"exit 0\" TERM; while :; do sleep 1; done']\n",
    ));
    // The daemon's worker starts the queued agent in a detached session.
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let repo = fixture.repo.to_str().unwrap();
    let mut first = fixture
        .command()
        .args([
            "start", "--wait", repo, "--branch", "first", "--here", "--agent", "waiter",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("the first agent start", || {
        fixture
            .ok(&["list"])
            .as_array()
            .unwrap()
            .iter()
            .any(|workspace| workspace["name"] == "first" && workspace["running"] == true)
            && support::queued_entries(fixture.ok(&["queue"])) == serde_json::json!([])
    });
    let output = fixture
        .command()
        .env("SHOAL_OUTPUT", "text")
        .args([
            "--json", "start", "--wait", repo, "--branch", "second", "--agent", "recorder",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    // Without a terminal it creates the workspace, then reports the agent
    // its preparation queued there.
    let stdout = String::from_utf8(output.stdout).unwrap();
    let queued: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert_eq!(queued["state"], "queued", "{queued}");
    // Removal frees the slot, which a stopped agent keeps for its resume.
    fixture.ok(&["stop", &fixture.id("first")]);
    first.wait().unwrap();
    fixture.ok(&["rm", "--wait", &fixture.id("first"), "--yes"]);
    let recorded = fixture.root.path().join("queued-output");
    wait_until("the queued agent start", || recorded.exists());
    wait_until("the queued agent's record", || {
        !fs::read_to_string(&recorded).unwrap().is_empty()
    });
    assert_eq!(fs::read_to_string(&recorded).unwrap(), "text");
    fixture.ok(&["stop", &fixture.id("second")]);
}

/// A start without a terminal, as from another agent's tool call run in a
/// zmx session, returns once setup ends and reports the agent it queued,
/// which the daemon starts in a session of its own that outlives the caller.
#[test]
fn a_start_without_a_terminal_leaves_its_agent_to_the_daemon() {
    let fixture = Fixture::with_config(Some(&format!(
        "{UNLIMITED_AGENTS}[agents.waiter]\ncommand = ['sh', '-c', 'touch \"$HOME/waiter-started\"; trap \"exit 0\" TERM; while :; do sleep 1; done']\n",
    )));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let repo = fixture.repo.to_str().unwrap();
    let output = fixture
        .command()
        .args([
            "--json", "start", "--wait", repo, "--branch", "detached", "--agent", "waiter",
        ])
        .env("ZMX_SESSION", "outer")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let reported: Vec<Value> = (stdout.lines())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(reported[0]["name"], "detached", "{stdout}");
    let entry = reported.last().unwrap();
    assert_eq!(entry["agent"], "waiter", "{stdout}");
    // The caller's own session stays its own, since the agent left it.
    let labelled = zmx_calls(&fixture);
    assert!(
        !(labelled.iter()).any(|call| call.starts_with(&["set".into(), "outer".into()])),
        "{labelled:?}"
    );
    // The caller has exited; the agent runs on in the daemon's session.
    let started = fixture.root.path().join("waiter-started");
    wait_until("the detached agent start", || started.exists());
    wait_until("the detached agent's execution", || {
        fixture.ok(&["status", &fixture.id("detached")])["executions"]
            .as_array()
            .is_some_and(|executions| !executions.is_empty())
    });
    fixture.ok(&["stop", &fixture.id("detached")]);
}

/// Without a terminal, as from another agent's tool call, `shoal resume
/// --now` has the daemon start each restore at once, whatever the limit,
/// instead of naming commands to run them here, and so does resuming a last
/// session by itself.
#[test]
fn resume_now_without_a_terminal_has_the_daemon_start_its_restores() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n[agents.waiter]\ncommand = ['sh', '-c', 'exit 0']\nresume_command = ['sh', '-c', 'trap \"exit 0\" TERM; touch restored; while :; do sleep 1; done']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let mut paths = Vec::new();
    for (name, record) in [("first", "recovery"), ("second", "last-session")] {
        let workspace = fixture.add(name);
        let state = fixture
            .root
            .path()
            .join("state/workspaces")
            .join(workspace["id"].as_str().unwrap());
        fs::create_dir_all(&state).unwrap();
        fs::write(
            state.join(format!("{name}-agent.{record}.json")),
            format!(r#"{{"execution":"{name}-agent","agent":"waiter","mode":"worker"}}"#),
        )
        .unwrap();
        paths.push(PathBuf::from(workspace["path"].as_str().unwrap()));
    }
    // A last session never waits for a slot, so it needs no --now.
    let (first, second) = (fixture.id("first"), fixture.id("second"));
    for (args, path) in [&[first.as_str(), "--now"][..], &[second.as_str()]]
        .iter()
        .zip(&paths)
    {
        let resumed = fixture.ok(&[&["resume"][..], args].concat());
        let queued = resumed["queued"].as_array().unwrap();
        assert_eq!(queued.len(), 1, "{resumed}");
        assert_eq!(queued[0]["state"], "starting", "{resumed}");
        wait_until("the restore", || path.join("restored").exists());
    }
    fixture.ok(&["stop", &fixture.id("first")]);
    fixture.ok(&["stop", &fixture.id("second")]);
}

/// Without a terminal, a resume the daemon would start from the background
/// is refused before anything is queued when no host can take it, naming
/// the restore in place.
#[test]
fn resume_without_a_terminal_or_host_is_refused_before_queuing() {
    let fixture = Fixture::with_config(Some(&format!(
        "{NO_BACKGROUND_HOST}[agents.waiter]\ncommand = ['sh', '-c', 'exit 0']\n"
    )));
    let workspace = fixture.add("stopped");
    let state = fixture
        .root
        .path()
        .join("state/workspaces")
        .join(workspace["id"].as_str().unwrap());
    fs::create_dir_all(&state).unwrap();
    let record = state.join("stopped-agent.recovery.json");
    fs::write(&record, r#"{"agent":"waiter","mode":"worker"}"#).unwrap();
    let output = fixture
        .command()
        .args(["resume", &fixture.id("stopped"), "--now"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--focus"),
        "{}",
        printed(&output)
    );
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue"])),
        serde_json::json!([])
    );
    assert!(record.exists());
}

/// Config under which no host takes the starts the daemon opens in the
/// background: its default host is off.
const NO_BACKGROUND_HOST: &str =
    "[terminal]\ndefault_host = \"tmux\"\n[terminal.tmux]\nenabled = false\n";

/// `shoal resume` queues restores, which the daemon starts in detached
/// sessions as `max_heavy_agents` allows, leaving out done workspaces.
#[test]
fn resume_queues_restores_that_start_as_agent_slots_free() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n[agents.waiter]\ncommand = ['sh', '-c', 'exit 0']\nresume_command = ['sh', '-c', 'trap \"exit 0\" TERM; touch restored; while :; do sleep 1; done']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let (mut paths, mut numbers) = (Vec::new(), Vec::new());
    for name in ["first", "second", "third", "finished"] {
        let workspace = fixture.add(name);
        numbers.push(workspace["number"].to_string());
        let state = fixture
            .root
            .path()
            .join("state/workspaces")
            .join(workspace["id"].as_str().unwrap());
        fs::create_dir_all(&state).unwrap();
        // The third agent is a last session, which `--all` queues too.
        let kind = if name == "third" {
            "last-session"
        } else {
            "recovery"
        };
        fs::write(
            state.join(format!("{name}-agent.{kind}.json")),
            format!(r#"{{"execution":"{name}-agent","agent":"waiter","mode":"worker"}}"#),
        )
        .unwrap();
        paths.push(PathBuf::from(workspace["path"].as_str().unwrap()));
    }
    fixture.ok(&["done", &fixture.id("finished")]);

    let queued = fixture.ok(&["resume", "--all"]);
    let names: Vec<_> = queued["queued"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["first", "second", "third"], "{queued}");
    wait_until("the first restore", || paths[0].join("restored").exists());
    // The restored agent takes the only slot, so the others wait.
    let waiting = support::queued_entries(fixture.ok(&["queue"]));
    assert_eq!(waiting.as_array().unwrap().len(), 2, "{waiting}");
    assert_eq!(waiting[0]["name"], "second", "{waiting}");
    assert_eq!(waiting[0]["state"], "queued", "{waiting}");
    let sent = zmx_calls(&fixture)
        .into_iter()
        .find(|call| call.starts_with(&["send".into(), "first".into()]))
        .unwrap();
    assert!(
        sent[2].contains(" --execution first-agent --focus --queue-entry "),
        "{sent:?}"
    );
    // A space's number starts its queued restore now, as the notices of a
    // stopped agent name it.
    fixture.ok(&["queue", "start", &numbers[1]]);
    wait_until("the second restore", || paths[1].join("restored").exists());

    fixture.ok(&["stop", &fixture.id("first")]);
    fixture.ok(&["rm", "--wait", &fixture.id("first"), "--yes"]);
    wait_until("the second restore", || paths[1].join("restored").exists());
    assert!(!paths[3].join("restored").exists());
    // Stopping everything also cancels the restore still waiting.
    fixture.ok(&["stop", "--all"]);
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue"])),
        serde_json::json!([])
    );
    assert!(!paths[2].join("restored").exists());
}

/// An existing workspace's start on a terminal refuses what it cannot take
/// before a picker asks anything: a blocker the daemon knows nothing of, and
/// a flag only a new workspace takes on the branch the workspace has. No
/// agent is named, so a picker would ask for one.
#[test]
fn an_existing_workspaces_start_refuses_its_arguments_before_prompting() {
    let fixture = Fixture::new();
    let workspace = fixture.add("owned");
    let id = workspace["id"].as_str().unwrap();
    let repo = fixture.repo.to_str().unwrap();
    for (args, refusal) in [
        (
            vec!["start", "--in", id, "--add-blocker", "missing"],
            "missing",
        ),
        (
            vec!["start", repo, "--branch", "owned", "--name", "other"],
            "--name applies to a new workspace",
        ),
        (
            vec!["start", repo, "--copy", id, "--branch", "owned"],
            "--copy applies to a new workspace",
        ),
    ] {
        fixture.assert_refused_before_prompting(&args, refusal);
    }
}

/// A start on a branch link to a branch its remote lacks is refused before
/// a picker asks for the agent it names none of.
#[test]
fn a_branch_links_start_refuses_a_missing_branch_before_prompting() {
    let fixture = Fixture::new();
    fixture.add_github_origin();
    // The origin is served from a bare clone, which has no branch `missing`.
    let origin = fixture.root.path().join("origin.git");
    git(
        &fixture.repo,
        &["clone", "--bare", ".", origin.to_str().unwrap()],
    );
    let ssh = fixture.root.path().join("bin/origin-ssh");
    let serve = format!("#!/bin/sh\nexec git-upload-pack '{}'\n", origin.display());
    install_test_script(&ssh, &serve);
    git(
        &fixture.repo,
        &["config", "core.sshCommand", ssh.to_str().unwrap()],
    );
    let link = "https://github.com/team/project/tree/missing";
    fixture.assert_refused_before_prompting(&["start", link], "missing");
}

/// A start on an issue whose earlier workspace cannot reopen, as one whose
/// setup failed, is refused before a picker asks for its agent.
#[test]
fn an_issue_start_refuses_a_workspace_that_cannot_reopen_before_prompting() {
    let fixture = Fixture::new();
    fixture.add_github_origin();
    fixture.script_github(&github_issue(37, "Sort the queue", "Body."));
    let repo = fixture.repo.to_str().unwrap();
    commit_resource_config(&fixture.repo, "git_profile = 'missing'\n");
    let failed = fixture.run(&["create", repo, "--issue", "37"]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    let args = ["start", repo, "--mode", "worker", "--issue", "37"];
    fixture.assert_refused_before_prompting(&args, "is failed");
}

/// A copy's start in a repository named by a number, which beside a branch
/// names the repository, takes it as the copy's own.
#[test]
fn a_copy_takes_a_numeric_repository_beside_a_branch() {
    let fixture = Fixture::new();
    fixture.ok(&["repo", "rename", fixture.repo.to_str().unwrap(), "007"]);
    let source = fixture.add("source");
    let id = source["id"].as_str().unwrap();
    let copy = fixture.ok(&["create", "007", "--copy", id, "--branch", "new"]);
    assert_eq!(copy["branch"], "new");
}

/// A start in an existing workspace that names no agent, without an
/// `agent.default` or a terminal to pick one, is refused before it queues
/// anything.
#[test]
fn an_existing_workspaces_start_without_an_agent_or_default_is_refused() {
    let fixture = Fixture::new();
    let workspace = fixture.add("owned");
    let id = workspace["id"].as_str().unwrap();

    let refused = fixture.run(&["start", "--in", id, "--here"]);

    assert!(!refused.status.success(), "{}", printed(&refused));
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("agent.default"),
        "{}",
        printed(&refused)
    );
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue"])),
        serde_json::json!([])
    );
}

/// Without a terminal, a start that names no agent queues `agent.default`
/// with the mode and task it names, in a new chat as in an existing
/// workspace.
#[test]
fn a_start_without_an_agent_queues_the_default_with_its_mode_and_task() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n[agent]\ndefault = 'waiter'\n[agents.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n",
    ));
    let repo = fixture.repo.to_str().unwrap();
    let workspace = fixture.add("owned");
    let id = workspace["id"].as_str().unwrap();

    for (args, mode) in [
        (
            &["start", repo, "--mode", "plan", "--", "Plan it"][..],
            "plan",
        ),
        (
            &["start", "--in", id, "--mode", "worker", "--", "Fix it"],
            "worker",
        ),
    ] {
        let output = fixture.run(&[&["--json"][..], args].concat());
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
        // It reports the agent's queue entry as queued, whether or not the
        // queue has started it since: last after its workspace, or inside
        // a chat's launch.
        let stdout = String::from_utf8_lossy(&output.stdout);
        let reported: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
        let entry = reported.get("entry").unwrap_or(&reported);
        assert_eq!(entry["agent"], "waiter", "{entry}");
        assert_eq!(entry["mode"], mode, "{entry}");
    }
}
