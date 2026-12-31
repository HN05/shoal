use super::chats::{
    chat_args, chat_session_fixture, install_recording_agent, journal, save_running_chat,
};
use super::forge::{forge_origin, forgejo_pull, github_issue, script_api};
use super::zmx::{created_zmx_session, wait_zmx_sessions_ended, zmx_calls};
use super::*;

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

#[test]
fn start_runs_the_childs_agent_from_a_fork_of_the_parents_session() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.claude]\ncommand = ['sh', '-c', 'exec sh \"$HOME/agent.sh\" \"$@\"', 'claude']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    fs::write(
        fixture.root.path().join("agent.sh"),
        format!(
            "if [ \"$1\" = --resume ]; then printf '%s\\0' \"$@\" > \"$HOME/forked.tmp\"; mv \"$HOME/forked.tmp\" \"$HOME/forked\"; exit 0; fi\n\
             printf '{{\"session_id\":\"parent-session\"}}' | '{shoal}' internal agent-state idle >/dev/null || exit 3\n\
             '{shoal}' --json start \"$(cat \"$HOME/repo-path\")\" --branch refused --fork --agent pi 2> \"$HOME/refused.err\"\n\
             '{shoal}' --json start \"$(cat \"$HOME/repo-path\")\" --branch child --fork --prompt 'Take the child part' > \"$HOME/split.json\" 2> \"$HOME/split.err\"\n",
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
    let started = fs::read_to_string(home.join("split.json")).unwrap();
    let queued: Value = serde_json::from_str(started.lines().last().unwrap_or_default())
        .unwrap_or_else(|error| {
            panic!(
                "{error}: {started}{}",
                fs::read_to_string(home.join("split.err")).unwrap()
            )
        });
    assert_eq!(queued["agent"], "claude", "{queued}");
    let refused = fs::read_to_string(home.join("refused.err")).unwrap();
    assert!(refused.contains("cannot fork a session of pi"), "{refused}");
    let names = fixture.ok(&["list"]).to_string();
    assert!(!names.contains("\"refused\""), "{names}");
    assert_forked(&fixture, "Take the child part");
}

#[test]
fn start_runs_the_childs_agent_from_a_fork_of_the_parent_chats_session() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.claude]\ncommand = ['sh', '-c', 'exec sh \"$HOME/agent.sh\" \"$@\"', 'claude']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    fs::write(
        fixture.root.path().join("agent.sh"),
        format!(
            "if [ \"$1\" = --resume ]; then printf '%s\\0' \"$@\" > \"$HOME/forked.tmp\"; mv \"$HOME/forked.tmp\" \"$HOME/forked\"; exit 0; fi\n\
             printf '{{\"session_id\":\"parent-session\"}}' | '{shoal}' internal agent-state idle >/dev/null || exit 3\n\
             '{shoal}' --json start \"$(cat \"$HOME/repo-path\")\" --branch child --fork --prompt 'Build the plan' > \"$HOME/split.json\" 2> \"$HOME/split.err\"\n",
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
    let child = fixture.space(&fixture.id("child"));
    assert_eq!(child["parent"]["name"], "plan", "{child}");
    assert_forked(&fixture, "Build the plan");
}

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
    let message = args.last().unwrap();
    assert!(
        message.starts_with(&format!("{task}\n\nImplement this")),
        "{args:?}"
    );
    assert_eq!(message.matches(task).count(), 1, "{args:?}");
}

#[test]
fn start_runs_a_copys_agent_from_a_fork_of_the_copied_workspaces_session() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.claude]\ncommand = ['sh', '-c', 'exec sh \"$HOME/agent.sh\" \"$@\"', 'claude']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    fs::write(
        fixture.root.path().join("agent.sh"),
        format!(
            "if [ \"$1\" = --resume ]; then printf '%s\\0' \"$@\" > \"$HOME/forked.tmp\"; mv \"$HOME/forked.tmp\" \"$HOME/forked\"; exit 0; fi\n\
             printf '{{\"session_id\":\"parent-session\"}}' | '{shoal}' internal agent-state idle >/dev/null || exit 3\n\
             echo 'half done' > untracked\n\
             '{shoal}' --json start --copy --fork --prompt 'Try another approach' > \"$HOME/copy.json\" 2> \"$HOME/copy.err\"\n",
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
    let copy = || fixture.space(&fixture.id("parent-copy"));
    wait_until("the copy's preparation", || {
        copy()["copied_from"].is_object()
    });
    let copy = &copy();
    assert_eq!(copy["branch"], "parent-copy", "{copy} {errors}");
    assert_eq!(copy["copied_from"]["workspace"]["name"], "parent", "{copy}");
    let path = Path::new(copy["path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(path.join("untracked")).unwrap(),
        "half done\n"
    );
    assert_forked(&fixture, "Try another approach");
}

#[test]
fn a_detached_start_returns_once_its_workspace_is_recorded() {
    let config = "[agents.profiles.waiter]\ncommand = ['sh', '-c', 'exit 0']\n";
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
        serde_json::json!(["its setup"]),
        "{entry}"
    );
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    wait_until("the worktree", || path.join("setup.sh").exists());
    fs::write(path.join("go"), "").unwrap();
    let id = fixture.id("child");
    wait_until("the setup", || fixture.space(&id)["state"] == "ready");
}

#[test]
fn a_scoped_start_runs_its_agent_here_as_the_childs() {
    let config = "[agents.profiles.waiter]\ncommand = ['sh', '-c', '. \"$HOME/agent.sh\"']\n";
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
    let child = &fixture.space(&fixture.id("child"));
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

#[test]
fn a_scoped_start_records_a_blocked_workspace_at_once() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.waiter]\ncommand = ['sh', '-c', 'exit 0']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    fixture.add("parent");
    fixture.add("blocker");
    let parent = &fixture.space(&fixture.id("parent"));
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
    let blocker_path = fixture.space(&blocker)["path"].clone();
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
        entry["blockers"]
            .as_array()
            .unwrap()
            .contains(&Value::String(format!("blocker ({blocker})"))),
        "{entry}"
    );
    let child = &fixture.space(&fixture.id("child"));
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
    let child = fixture.id("child");
    wait_until("the child's worktree", || {
        fixture.space(&child)["state"] == "ready"
    });
    assert!(!path.join("blocked-on").exists());
}

/// A copy of a workspace still preparing waits for that preparation.
#[test]
fn a_copy_waits_for_its_source_to_prepare() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.waiter]\ncommand = ['sh', '-c', 'exit 0']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    fixture.add("blocker");
    let blocker = fixture.id("blocker");
    let repo = fixture.repo.to_str().unwrap();
    let held = ["--agent", "waiter", "--add-blocker", &blocker];
    let started = fixture.run(&[&["start", repo, "--branch", "source"][..], &held].concat());
    assert!(started.status.success(), "{}", printed(&started));
    let source = fixture.id("source");
    let copied = [
        "start", "1", "--copy", &source, "--branch", "copied", "--agent", "waiter",
    ];
    let created = fixture.run(&copied);
    assert!(created.status.success(), "{}", printed(&created));
    let copy = fixture.id("copied");
    let waiting = &fixture.space(&copy);
    assert_eq!(waiting["preparation_waits"]["for"], "copy", "{waiting}");
    fixture.ok(&["done", &blocker]);
    wait_until("the copy's worktree", || {
        fixture.space(&copy)["state"] == "ready"
    });
}

#[test]
fn add_starts_agents_only_after_creation_and_preserves_workspace_on_exit() {
    let fixture = Fixture::with_config(Some("machine.max_heavy_agents = 1000\n"));
    let bin = fixture.root.path().join("add-agent-bin");
    fs::create_dir(&bin).unwrap();
    let inspection = fixture.root.path().join("agent-inspection.json");
    let directive = fixture.root.path().join("directive");
    for agent in ["codex", "claude"] {
        let stub = bin.join(agent);
        install_test_script_with_mode(
            &stub,
            r#"#!/bin/sh
"$SHOAL_TEST_BIN" --state-dir "$SHOAL_TEST_STATE" --json view s./usage > "$SHOAL_TEST_INSPECTION" || exit 99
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
        let during = shown_section(&during);
        assert_eq!(
            during["executions"].as_array().unwrap().len(),
            1,
            "{during}"
        );
        let after = fixture.space(&fixture.id(name));
        let after_usage = fixture.section(&fixture.id(name), "usage");
        assert_eq!(after_usage["executions"], serde_json::json!([]));
        let path = after["path"].as_str().unwrap();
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

    fs::remove_file(bin.join("codex")).unwrap();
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

    let config = config_dir.join("config.toml");
    let fixed = fs::read_to_string(&config).unwrap();
    let agent = "\n[agents.profiles.codex]\ncommand = ['{path}/missing-codex']\n";
    fs::write(&config, format!("{fixed}{agent}")).unwrap();
    fixture.ok(&["config", "reload"]);
    let output = add("failed-agent");
    assert!(!output.status.success());
    let workspace = fixture.space(&fixture.id("failed-agent"));
    assert!(
        Path::new(workspace["path"].as_str().unwrap())
            .join("tracked")
            .exists()
    );
    let usage = fixture.section(&fixture.id("failed-agent"), "usage");
    assert_eq!(usage["executions"], serde_json::json!([]));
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
        .args(["open", ".", "--app", "claude"])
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
    for target in [workspace["id"].as_str().unwrap(), "."] {
        let mut command = fixture.command();
        command
            .current_dir(workspace["path"].as_str().unwrap())
            .args(["start", "--wait", "--here", "--agent", "claude", "--in"])
            .arg(target);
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
    let lines: Vec<_> = launched
        .lines()
        .skip_while(|line| *line != "existing")
        .collect();
    assert_eq!(
        lines,
        ["existing", "Fix the login", "retries"],
        "{launched}"
    );
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
    let refused = start(&["--here", "--name", "Other"]);
    assert!(!refused.status.success(), "{}", printed(&refused));
}

#[test]
fn start_branch_opens_or_creates_its_branch_as_typed() {
    let fixture = Fixture::new();
    let repo = fixture.repo.to_str().unwrap();
    git(&fixture.repo, &["branch", "kept"]);
    git(&fixture.repo, &["branch", "topic"]);
    let opened = fixture.started(&[repo, "--branch", "kept"]);
    assert_eq!(opened["branch"], "kept");
    let created = fixture.started(&[repo, "--branch", "fresh/part"]);
    assert_eq!(created["branch"], "fresh/part");
    let blocked = fixture.run(&support::fixture::stub_start(&[
        repo,
        "--branch",
        "topic/part",
    ]));
    assert!(!blocked.status.success(), "{}", printed(&blocked));
    let into = fixture.run(&support::fixture::stub_start(&[
        repo, "--branch", "kept", "--name", "Other",
    ]));
    assert!(!into.status.success(), "{}", printed(&into));
    assert!(
        String::from_utf8_lossy(&into.stderr).contains("--in"),
        "{}",
        printed(&into)
    );
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 2);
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
    let untracked = fixture.run(&support::fixture::stub_start(&[
        repo,
        "--branch",
        "origin/kept",
    ]));
    assert!(
        String::from_utf8_lossy(&untracked.stderr).contains("does not track"),
        "{}",
        printed(&untracked)
    );
}

#[test]
fn an_issue_start_reopening_a_busy_workspace_is_refused() {
    let fixture = Fixture::with_config(Some(WORKTREE_AT_START));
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
        let status = fixture.section(&id, "usage");
        !status["executions"].as_array().unwrap().is_empty()
    });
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
    let fixture = Fixture::with_config(Some(WORKTREE_AT_START));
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
    let mut closed = github_issue(37, "Sort the queue", "Body.");
    closed["GET repos/team/project/issues/37"]["body"]["state"] = "closed".into();
    fixture.script_github(&closed);
    let output = start(&["start", "--in", &id]);
    assert!(output.status.success(), "{}", printed(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Sort the queue"), "{stdout}");

    let output = start(&["start", "--in", &id, "--prompt", "Check the migration"]);
    assert!(output.status.success(), "{}", printed(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains("i37: Sort the queue"), "{stdout}");
    assert!(
        stdout.contains("Check the migration\n\nImplement this"),
        "{stdout}"
    );
}

#[test]
fn a_start_on_a_workspaces_branch_takes_a_mode_only_that_workspace_defines() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.quick]\ncommand = ['sh', '-c', 'exit 0']\n",
    ));
    let workspace = fixture.add("topic");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(
        path.join(".shoal.toml"),
        "[modes.triage]\ninstructions = 'Triage it.'\n",
    )
    .unwrap();
    let repo = fixture.repo.to_str().unwrap();
    let output = fixture.run(&[
        "start", "--wait", repo, "--branch", "topic", "--mode", "triage", "--here", "--agent",
        "quick",
    ]);
    assert!(output.status.success(), "{}", printed(&output));
    let status = fixture.space(&fixture.id("topic"));
    assert_eq!(status["mode"], "triage", "{status}");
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
        let status = fixture.section(&fixture.id("busy"), "usage");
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
    let agent_tmp = fixture.root.path().join("agent-tmp");
    fs::create_dir(&agent_tmp).unwrap();
    let config = fixture.root.path().join(".config/shoal/config.toml");
    let text = fs::read_to_string(&config).unwrap();
    let text = format!("agents.dirs = ['/tmp', '{}']\n{text}", agent_tmp.display());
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
        "[agents]\ndefault = 'pi'\nmodel = 'shared-model'\neffort = 'high'\n[agents.profiles.codex]\nmodel = 'gpt'\neffort = 'low'\n",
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
    let pi = arguments(launch(&[
        "start",
        "--in",
        &fixture.id("models"),
        "--here",
        "--agent",
        "pi",
    ]));
    assert!(
        !pi.iter().any(|arg| arg == "shared-model" || arg == "high"),
        "{pi:?}"
    );
    for flag in ["--model", "--effort"] {
        let output = launch(&[
            "start",
            "--wait",
            repo,
            "--branch",
            "unsupported",
            "--agent",
            "pi",
            flag,
            "custom",
        ]);
        assert!(!output.status.success(), "{}", printed(&output));
        let error = printed(&output).to_string();
        assert!(error.contains(&format!("{}_args", &flag[2..])), "{error}");
    }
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
    let split = scoped_command(
        &fixture,
        "parent",
        &support::fixture::stub_start(&["--branch", "child"]),
    );
    assert!(split.status.success(), "{}", printed(&split));
    let child: Value = support::fixture::first_json(&split.stdout);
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
    let inside = brief(&child["path"]);
    assert!(inside.contains("workspace child"), "{inside}");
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
                command.current_dir(path).arg(".");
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
                fixture.section(&fixture.id("desktop"), "usage")["executions"],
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

type HandOff = (PathBuf, std::collections::BTreeSet<PathBuf>);

fn chat_opening_fixture() -> Fixture {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.claude]\ncommand = ['sh', '-c', '. \"$HOME/chat-agent.sh\"', 'agent']\n",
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

fn hand_off(home: &Path) -> HandOff {
    let directory = fs::read_to_string(home.join("codex-dir")).unwrap();
    let config: toml::Value =
        toml::from_str(&fs::read_to_string(home.join("codex-config")).unwrap()).unwrap();
    let trusted = (config["projects"].as_table().unwrap().keys())
        .map(|path| fs::canonicalize(path).unwrap())
        .collect();
    (PathBuf::from(directory.trim_end()), trusted)
}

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
        "[agents.profiles.claude]\ncommand = ['claude', '{diff_base}']\n",
    ));
    let home = fixture.root.path();
    let config = home.join(".config/shoal/config.toml");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str(&format!(
        "[env]\nCODEX_HOME = '{}/codex-{{workspace}}'\n",
        home.display()
    ));
    fs::write(&config, text).unwrap();
    assert!(fixture.run(&["config", "reload"]).status.success());
    install_hook_script(
        fixture.repo.join("pre-remove.sh"),
        "test ! -f fail-removal || exit 3\n",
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
    fixture.started(&[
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
         \n[agents.profiles.claude-direct]\nbase = 'claude'\nenv = { CLAUDE_CONFIG_DIR = '~/direct' }\nenv_remove = ['PROXY_URL', 'INHERITED_TOKEN', 'WEB_PORT']\n[agents.profiles.claude-port]\nbase = 'claude'\nenv = { WEB_PORT = '1' }\n",
    );
    let chat_profile = "[agents.profiles.claude-chat]\nbase = 'claude-direct'\nenv = { CLAUDE_CONFIG_DIR = '~/chat' }\n";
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

    assert!(env.lines().any(|line| line == reserved), "{env}");
    let (_, env) = launch("claude-port");
    assert!(env.lines().any(|line| line == reserved), "{env}");

    let (_, env) = launch("claude");
    for kept in ["PROXY_URL=http://proxy", "INHERITED_TOKEN=secret"] {
        assert!(env.lines().any(|line| line == kept), "{env}");
    }
    assert!(!env.contains("CLAUDE_CONFIG_DIR="), "{env}");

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
    // `agents.dirs`, `/tmp` by default, is outside both, so it gets its own.
    let tmp = fs::canonicalize("/tmp").unwrap();
    let keys = [checkout.as_path(), directory.as_path(), tmp.as_path()];
    let bin = home.join("bin");
    install_test_script(bin.join("claude"), "#!/bin/sh\nexit 0\n");
    let config = home.join(".claude.json");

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
    let external = home.join("external/workspace");
    let workspace = fixture.started(&[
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
    let id = fixture.id("trusted");
    for args in [
        &["start", "--in", ".", "--here", "--agent", "codex"][..],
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
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.none]\ncommand = ['agent-probe']\n[modes.worker]\nworktree = true\n",
    ));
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
        let offered = fs::read_to_string(fixture.root.path().join("picker-input")).unwrap();
        assert!(!offered.contains("No agent"), "{offered}");
        let inspection = fixture.space(&fixture.id("Pick an agent"));
        let inspection_usage = fixture.section(&fixture.id("Pick an agent"), "usage");
        assert_eq!(inspection["state"], "ready");
        assert_eq!(inspection_usage["executions"], serde_json::json!([]));
        let prompt = fs::read_to_string(&agent_args).unwrap();
        assert!(prompt.contains("Issue context"), "{prompt}");
        fs::remove_file(&agent_args).unwrap();
        fixture.ok(&["rm", "--wait", &fixture.id("Pick an agent"), "--yes"]);
    }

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
    let workspace = fixture.started(&[
        fixture.repo.to_str().unwrap(),
        "--branch",
        "configured-agent",
    ]);
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join(".shoal.toml"),
        "[agents.profiles.claude]\ncommand = ['printf', '%s\\n', '{workspace}', '{args}', '{branch}', '{path}', 'prompt={prompt}']\n[agents.profiles.codex]\ncommand = ['printf', '%s\\n', '{args}', 'custom default', 'prompt={prompt}']\n"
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
        "agents.default = 'helper'\nrules.worker.text = 'Follow {branch}'\n[agents.profiles.helper]\ncommand = ['missing-global-launcher']\n[modes.worker]\nworktree = true\n",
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
        "[agents.profiles.helper]\ncommand = ['fake-agent', '--prompt={prompt}', '{args}', '{branch}']\n",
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
    for value in [
        "Literal {branch}",
        "https://github.com/team/project/issues/37",
        "$(false)",
    ] {
        assert!(prompt.contains(value), "{prompt}");
    }
    assert_eq!(rest, format!("literal {{prompt}}\0{branch}\0"));
    assert_eq!(
        fixture.section(workspace["id"].as_str().unwrap(), "usage")["executions"],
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
    let args = fs::read_to_string(fixture.root.path().join("agent-args")).unwrap();
    assert!(
        args.starts_with(&format!("--prompt={GUIDANCE_START}")),
        "{args}"
    );
    assert!(
        args.ends_with(&format!("\0literal {{prompt}}\0{branch}\0")),
        "{args}"
    );

    fs::write(
        &saved,
        "[agents.profiles.helper]\ncommand = ['fake-agent', '{args}']\n",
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

#[test]
fn start_gives_the_agent_permissions_and_records_them() {
    let fixture = Fixture::with_config(Some(
        "agents.default = 'helper'\n[agents.profiles.helper]\ncommand = ['fake-agent']\n",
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
    let narrowed = fixture.space(&fixture.id("narrowed"));
    assert_eq!(
        narrowed["narrowing"],
        serde_json::json!({"push": "propose", "merge": "direct"}),
        "{narrowed}"
    );
    let section = fixture.section(&fixture.id("narrowed"), "permissions");
    for (key, value) in [("push", "propose"), ("merge", "direct")] {
        let permission = &section["permissions"][key];
        assert_eq!(
            (permission["value"].as_str(), permission["from"].as_str()),
            (Some(value), Some("given")),
            "{section}"
        );
    }
    assert_eq!(
        section["permissions"]["issue_open"]["from"], "mode",
        "{section}"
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
    let chats = fixture.ok(&["list", "--no-worktree"]);
    assert_eq!(
        chats[0]["narrowing"],
        serde_json::json!({"api_writes": "direct"}),
        "{chats}"
    );
}

fn stop_narrowed_agent(fixture: &mut Fixture, workspace: &Value) {
    fixture.save_agent(
        workspace["id"].as_str().unwrap(),
        "stopped-agent",
        r#"{"agent":"waiter","mode":"worker","narrowing":{"push":"propose"}}"#,
    );
}

#[test]
fn resume_changes_the_permissions_a_stopped_agent_was_given() {
    let mut fixture = Fixture::with_config(Some(&format!(
        "{NO_BACKGROUND_HOST}[agents.profiles.waiter]\ncommand = ['sh', '-c', 'exit 0']\nresume_command = ['sh', '-c', 'exit 0']\n",
    )));
    let workspace = fixture.add("stopped");
    let narrowing = |fixture: &Fixture| fixture.space(&fixture.id("stopped"))["narrowing"].clone();
    let resume = |fixture: &Fixture, args: &[&str]| {
        let resume = [
            "resume",
            &fixture.id("stopped"),
            "--execution",
            "stopped-agent",
            "--focus",
        ];
        fixture.run(&[&resume[..], args].concat())
    };
    stop_narrowed_agent(&mut fixture, &workspace);
    let output = resume(&fixture, &[]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(narrowing(&fixture), serde_json::json!({"push": "propose"}));

    stop_narrowed_agent(&mut fixture, &workspace);
    let kept = |fixture: &Fixture| {
        let record = fixture.saved_record(workspace["id"].as_str().unwrap(), "stopped-agent");
        serde_json::to_value(record.unwrap()).unwrap()
    };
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
    assert_eq!(
        kept(&fixture)["narrowing"],
        serde_json::json!({"push": "propose"})
    );
    let output = resume(&fixture, &["--permission", "merge=direct"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        narrowing(&fixture),
        serde_json::json!({"push": "propose", "merge": "direct"})
    );
    stop_narrowed_agent(&mut fixture, &workspace);
    let output = resume(&fixture, &["--permission", "push=mode"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(narrowing(&fixture), Value::Null);
}

fn queued_restore_narrowing(args: &[&str]) -> Value {
    let mut fixture = Fixture::with_config(Some(
        "[agents.profiles.waiter]\ncommand = ['sh', '-c', 'exit 0']\nresume_command = ['sh', '-c', 'trap \"exit 0\" TERM; touch restored; while :; do sleep 1; done']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let workspace = fixture.add("stopped");
    stop_narrowed_agent(&mut fixture, &workspace);
    let queued = fixture.ok(&[&["resume", &fixture.id("stopped")][..], args].concat());
    assert_eq!(queued["queued"].as_array().unwrap().len(), 1, "{queued}");
    let path = Path::new(workspace["path"].as_str().unwrap());
    wait_until("the restore", || path.join("restored").exists());
    let status = fixture.space(&fixture.id("stopped"));
    fixture.ok(&["stop", &fixture.id("stopped")]);
    status["narrowing"].clone()
}

#[test]
fn a_queued_restore_keeps_the_recorded_narrowing() {
    assert_eq!(
        queued_restore_narrowing(&[]),
        serde_json::json!({"push": "propose"})
    );
}

#[test]
fn a_queued_restore_runs_with_the_permissions_its_resume_gave() {
    assert_eq!(
        queued_restore_narrowing(&["--permission", "api_writes=deny"]),
        serde_json::json!({"push": "propose", "api_writes": "deny"})
    );
}

#[test]
fn resume_changes_the_permissions_a_stopped_chat_was_given() {
    let mut fixture = chat_session_fixture();
    save_running_chat(&fixture, |fixture| {
        let output = fixture.run(&["daemon", "stop"]);
        assert!(output.status.success(), "{}", printed(&output));
    });
    assert!(fixture.daemon.child.wait().unwrap().success());
    fixture.restart();
    let narrowing =
        |fixture: &Fixture| fixture.ok(&["list", "--no-worktree"])[0]["narrowing"].clone();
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

    resume(&fixture, &["--permission", "push=propose"]);
    assert_eq!(narrowing(&fixture), serde_json::json!({"push": "propose"}));
    let wider = serde_json::json!({"push": "propose", "api_writes": "direct"});
    resume(&fixture, &["--permission", "api_writes=direct"]);
    assert_eq!(narrowing(&fixture), wider);
    resume(&fixture, &[]);
    assert_eq!(narrowing(&fixture), wider);
}

#[test]
fn start_runs_a_repositorys_own_mode_and_records_it() {
    let fixture = Fixture::with_config(Some(
        "agents.default = 'helper'\n[agents.profiles.helper]\ncommand = ['missing-global-launcher']\n",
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
        "[agents.profiles.helper]\ncommand = ['fake-agent', '--prompt={prompt}']\n\
         [modes.triage]\nworktree = true\nrules = ['triage']\ninstructions = 'Label #{issue.number}.'\n\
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
        let status = fixture.space(workspace["id"].as_str().unwrap());
        (workspace, remove_guidance(&args), status)
    };
    let (workspace, args, status) = start(&[
        "--mode",
        "triage",
        "--base",
        "HEAD",
        "--prompt",
        "Check {issue.title}.\nKeep order.",
    ]);
    let branch = workspace["branch"].as_str().unwrap();
    let heading = format!(
        "--prompt=Triage {branch}\n\ni37: Sort the queue\n\
         URL:      https://github.com/team/project/issues/37\n"
    );
    assert!(args.starts_with(&heading), "{args}");
    assert!(args.contains("\n  Body.\n"), "{args}");
    assert!(!args.contains("lookup failed"), "{args}");
    assert!(
        args.ends_with(
            "Shoal reports each later comment, edit, review and CI result.\n\nCheck {issue.title}.\nKeep order.\n\nLabel #37.\0"
        ),
        "{args}"
    );
    assert_eq!(status["mode"], "triage", "{status}");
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
    assert!(output.status.success(), "{}", printed(&output));
    assert!(!stderr.contains("no mode"), "{}", printed(&output));
    let reopened: Value =
        serde_json::from_slice(output.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(reopened["name"], "Sort the queue", "{}", printed(&output));
}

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
    let chats = fixture.ok(&["list", "--no-worktree"]);
    assert_eq!(chats[0]["parent"]["name"], "worker", "{chats}");
    assert_eq!(chats[0]["mode"], "chat", "{chats}");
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
        [
            "worker",
            "audit",
            "chat",
            "configure",
            "coordinate",
            "orchestrate",
            "plan"
        ],
        "{rows}"
    );
    let chats = fixture.ok(&["list", "--no-worktree"]);
    assert_eq!(chats[0]["mode"], "chat", "{chats}");
    let repo = fixture.repo.to_str().unwrap();
    let (_, rows) = fixture.pick(&["start", "--wait", repo, "--agent", "claude"], "none", "");
    assert_eq!(
        modes(&rows),
        ["worker", "audit", "chat", "coordinate", "plan"],
        "{rows}"
    );
}

#[test]
fn configured_ai_tools_run_as_agents_from_their_own_command() {
    let fixture = Fixture::with_config(Some(
        "rules.worker.text = 'Follow {branch}'\n[agents.profiles.droid]\ncommand = ['fake-droid', '{args}']\n[agents.profiles.notes]\nskill_dir = '~/notes'\n",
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

    let saved = fixture.root.path().join("saved.toml");
    fs::write(
        &saved,
        "[agents.profiles.droid]\ncommand = ['repo-droid']\n",
    )
    .unwrap();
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

    fs::write(
        Path::new(workspace["path"].as_str().unwrap()).join(".shoal.toml"),
        "[agents.profiles.repo-only]\ncommand = ['repo-droid']\n",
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
    let named = fixture.run(&["run", "repo-only", "-w", &fixture.id("provider")]);
    assert!(
        String::from_utf8_lossy(&named.stderr).contains("shoal start --in"),
        "{}",
        printed(&named)
    );

    fs::copy(bin.join("fake-droid"), bin.join("pi")).unwrap();
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("provider"),
        "--here",
        "--agent",
        "pi",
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

    let output = fixture.run(&["run", "notes", "-w", &fixture.id("provider")]);
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unknown command \"notes\""),
        "{}",
        printed(&output)
    );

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

fn without_launch_arguments<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut remaining = Vec::new();
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        if arg.starts_with("--add-dir=") {
            continue;
        }
        match (arg, args.clone().next()) {
            ("--settings", Some(value))
                if value.contains("internal deliver") || is_proxy_settings(value) => {}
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

/// The settings file the proxy of a Claude Code agent merges every
/// `--settings` of its launch into.
fn is_proxy_settings(value: &str) -> bool {
    Path::new(value).ends_with("claude-settings.json")
}

pub(crate) fn strip_shoal_arguments(text: &str, separator: char) -> String {
    let text = strip_guidance(text, separator);
    without_launch_arguments(&text.split(separator).collect::<Vec<_>>())
        .join(&separator.to_string())
}

pub(crate) const GUIDANCE_START: &str = "You are working in Shoal workspace ";

const SPACE_RULES: &str =
    include_str!("../../../crates/shoal-core/src/config/templates/space_rules.md");

const COMMANDS_RULE: &str =
    include_str!("../../../crates/shoal-core/src/config/templates/commands_rule.md");

const WORK_RULE: &str = include_str!("../../../crates/shoal-core/src/config/rules/work.md");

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

pub(crate) fn after_guidance(prompt: &str) -> String {
    assert!(prompt.starts_with(GUIDANCE_START), "{prompt}");
    remove_guidance(prompt)
}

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

fn labelled_issues() -> Fixture {
    let fixture = Fixture::with_config(Some(
        "[modes.plan]\nlabel = 'needs-plan'\n[modes.worker]\nworktree = true\nlabel = 'planned'\n",
    ));
    forge_origin(&fixture);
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

fn started_in(fixture: &Fixture) -> (bool, bool) {
    let workspace = fs::read_to_string(fixture.root.path().join("chat-workspace")).unwrap();
    let chat = fs::read_to_string(fixture.root.path().join("chat-id")).unwrap();
    (!workspace.trim().is_empty(), !chat.trim().is_empty())
}

#[test]
fn start_takes_the_mode_an_issues_labels_name() {
    let fixture = labelled_issues();
    let started_in = || started_in(&fixture);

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

    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &["start", "--wait", "--issue", "5", "--agent", "pi", "--here"],
        "",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.is_empty(), "{rows}");
    assert_eq!(started_in(), (true, false));

    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &["start", "--wait", "--issue", "3", "--agent", "pi", "--here"],
        "plan",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.contains("worker") && rows.contains("plan"), "{rows}");
    assert_eq!(started_in(), (false, true));

    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &["start", "--wait", "--issue", "4", "--agent", "pi", "--here"],
        "worker",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.contains("worker") && rows.contains("plan"), "{rows}");
    assert_eq!(started_in(), (true, false));

    fixture.add("read");
    let read = fixture.id("read");
    let (output, rows) = fixture.pick_in(
        &fixture.repo,
        &[
            "start", "--wait", "--read", &read, "--issue", "9", "--yes", "--agent", "pi", "--here",
        ],
        "",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.is_empty(), "{rows}");
    assert_eq!(started_in(), (false, true));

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
    let output = start("4");
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("plan (label needs-plan) and worker (label planned)"),
        "{error}"
    );
}

fn labelled_pull() -> Fixture {
    let fixture = Fixture::with_config(Some(
        "[modes.fixer]\nworktree = true\nlabel = 'fix-review'\ninstructions = 'Report findings.'\n\
         [modes.plan]\nlabel = 'needs-plan'\n",
    ));
    let author = forge_origin(&fixture);
    git(&author, &["switch", "-c", "fix"]);
    fs::write(author.join("fix"), "change\n").unwrap();
    git(&author, &["add", "fix"]);
    git_with_identity(&author, &["commit", "-m", "fix"]);
    git(&author, &["push", "origin", "fix"]);
    let mut pull = forgejo_pull(7, "open", "fix", &"7".repeat(40));
    pull["head"]["repo"]["full_name"] = "team/project".into();
    pull["labels"] = serde_json::json!([{"name": "fix-review"}, {"name": "needs-plan"}]);
    script_api(fixture.root.path(), "repos/team/project/pulls/7", &pull);
    let reviews = "repos/team/project/pulls/7/reviews?limit=50&page=1";
    script_api(fixture.root.path(), reviews, &serde_json::json!([]));
    let timeline = "repos/team/project/issues/7/timeline?limit=50&page=1";
    script_api(fixture.root.path(), timeline, &serde_json::json!([]));
    install_recording_agent(&fixture, "pi");
    fixture
}

#[test]
fn a_start_on_a_pr_number_takes_its_branch_and_the_mode_its_labels_name() {
    let fixture = labelled_pull();
    let args = [
        "--json",
        "start",
        "--wait",
        "--pr",
        "7",
        "--agent",
        "pi",
        "--here",
        "--prompt",
        "Check retries.",
    ];
    let output = fixture.output(fixture.command().args(args).current_dir(&fixture.repo));
    assert!(output.status.success(), "{}", printed(&output));
    let workspace: Value =
        serde_json::from_slice(output.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(workspace["branch"], "fix", "{workspace}");
    let args = chat_args(&fixture);
    let message = &args[0];
    assert!(message.contains("pr7: "), "{message}");
    assert!(
        message.ends_with("\n\nCheck retries.\n\nReport findings."),
        "{message}"
    );
    let status = fixture.space(workspace["id"].as_str().unwrap());
    assert_eq!(status["mode"], "fixer", "{status}");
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
    let output = fixture
        .command()
        .args(["start", "--mode", "chat", "--issue", "--agent", "pi"])
        .current_dir(&fixture.repo)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", printed(&output));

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

    let args = plan(
        &["https://forge.example/team/project/issues/12", "--yes"],
        "claude",
    );
    assert_eq!(args[0], "--append-system-prompt");
    assert!(!args[1].contains("Clarify retries"), "{}", args[1]);
    assert!(args.last().unwrap().contains("Clarify retries"), "{args:?}");
    let started = journal(&fixture)
        .into_iter()
        .rfind(|event| event["kind"] == "created" && event.get("worktree").is_none())
        .unwrap();
    assert_eq!(started["name"], "Clarify retries");
}

#[test]
fn add_queues_agents_past_max_heavy_agents_until_removed() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n",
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
            .any(|workspace| workspace["name"] == name && support::runs(workspace))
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
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 2);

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

    let shared = fixture.ok(&[
        "start", "--wait", repo, "--branch", "shared", "--name", "first", "--here", "--agent",
        "waiter",
    ]);
    assert_eq!(shared["state"], "queued", "{shared}");
    let named = fixture.run(&["rm", "--wait", "first", "--yes"]);
    assert!(!named.status.success());
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 4);
    fixture.ok(&["rm", "--wait", shared["id"].as_str().unwrap()]);
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue"])),
        serde_json::json!([])
    );
    fixture.ok(&["stop", &fixture.id("first")]);
    first.wait().unwrap();
}

#[test]
fn a_blocked_codex_start_delivers_the_issue_and_task_in_one_prompt() {
    let fixture = Fixture::with_config(Some(&format!(
        "{UNLIMITED_AGENTS}[modes.worker]\ninstructions = 'Work on #{{issue.number}}.'\n"
    )));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    install_recording_agent(&fixture, "codex");
    fixture.add("parent");
    fixture.add("blocker");
    fixture.add_github_origin();
    fixture.script_github(&github_issue(
        37,
        "Sort the queue",
        "Keep the order stable.",
    ));
    let blocker = fixture.id("blocker");
    let task = "Check {branch} first.\nTell me when the PR opens.";
    let output = scoped_command(
        &fixture,
        "parent",
        &[
            "start",
            "--agent",
            "codex",
            "--issue",
            "37",
            "--add-blocker",
            &blocker,
            "--",
            task,
        ],
    );
    assert!(output.status.success(), "{}", printed(&output));
    let queue = support::queued_entries(fixture.ok(&["queue"]));
    assert!(
        queue[0]["blockers"]
            .as_array()
            .unwrap()
            .contains(&Value::String(format!("blocker ({blocker})"))),
        "{queue}"
    );

    fixture.ok(&["done", &blocker]);
    wait_until("Codex to record its arguments", || {
        fixture.root.path().join("chat-output").exists()
    });
    let args = fs::read_to_string(fixture.root.path().join("chat-args")).unwrap();
    let args = strip_shoal_arguments(&args, '\0');
    let prompts = args.split_terminator('\0').collect::<Vec<_>>();
    let ["-c", instructions, prompt] = prompts.as_slice() else {
        panic!("expected the instructions and one Codex prompt, got {prompts:?}");
    };
    assert!(
        instructions.starts_with("developer_instructions="),
        "{instructions}"
    );
    assert!(prompt.contains("Keep the order stable."), "{prompt}");
    assert!(
        prompt.ends_with(&format!("\n\n{task}\n\nWork on #37.")),
        "{prompt}"
    );
}

#[test]
fn a_queued_issue_start_reopens_its_workspace_by_any_repository_name() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n[agents.profiles.counter]\ncommand = ['sh', '-c', 'echo run >> \"$HOME/counted\"']\n[modes.worker]\nworktree = true\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    fixture.add_github_origin();
    fixture.script_github(&github_issue(37, "Sort the queue", "Body."));
    let repo = fixture.repo.to_str().unwrap();
    let runs = || {
        fs::read_to_string(fixture.root.path().join("counted"))
            .map_or(0, |runs| runs.lines().count())
    };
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
            .any(|workspace| workspace["name"] == "first" && support::runs(workspace))
            && support::queued_entries(fixture.ok(&["queue"])) == serde_json::json!([])
    });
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

#[test]
fn a_queued_worker_start_opens_in_its_workspaces_terminal_host() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[terminal]\ndefault_host = 'herdr'\n[terminal.herdr]\nenabled = false\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n[agents.profiles.counter]\ncommand = ['sh', '-c', 'echo run >> \"$HOME/counted\"']\n",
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
            .any(|workspace| workspace["name"] == "first" && support::runs(workspace))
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

#[test]
fn queue_start_attaches_to_the_started_agents_session() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\nresume_command = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n[agents.profiles.missing]\ncommand = ['shoal-test-missing-agent']\n",
    ));
    let home = fixture.root.path();
    install_test_script(home.join("bin/zmx"), PASSTHROUGH_ZMX);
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
            .any(|workspace| workspace["name"] == "first" && support::runs(workspace))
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

#[test]
fn a_queued_agent_keeps_its_callers_output_setting() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n[agents.profiles.recorder]\ncommand = ['sh', '-c', 'printf %s \"${SHOAL_OUTPUT-unset}\" > \"$HOME/queued-output\"; trap \"exit 0\" TERM; while :; do sleep 1; done']\n",
    ));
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
            .any(|workspace| workspace["name"] == "first" && support::runs(workspace))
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
    let stdout = String::from_utf8(output.stdout).unwrap();
    let queued: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert_eq!(queued["state"], "queued", "{queued}");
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

#[test]
fn a_start_without_a_terminal_leaves_its_agent_to_the_daemon() {
    let fixture = Fixture::with_config(Some(&format!(
        "{UNLIMITED_AGENTS}[agents.profiles.waiter]\ncommand = ['sh', '-c', 'touch \"$HOME/waiter-started\"; trap \"exit 0\" TERM; while :; do sleep 1; done']\n",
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
    let labelled = zmx_calls(&fixture);
    assert!(
        !(labelled.iter()).any(|call| call.starts_with(&["set".into(), "outer".into()])),
        "{labelled:?}"
    );
    let started = fixture.root.path().join("waiter-started");
    wait_until("the detached agent start", || started.exists());
    wait_until("the detached agent's execution", || {
        fixture.section(&fixture.id("detached"), "usage")["executions"]
            .as_array()
            .is_some_and(|executions| !executions.is_empty())
    });
    fixture.ok(&["stop", &fixture.id("detached")]);
}

#[test]
fn resume_now_without_a_terminal_has_the_daemon_start_its_restores() {
    let mut fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'exit 0']\nresume_command = ['sh', '-c', 'trap \"exit 0\" TERM; touch restored; while :; do sleep 1; done']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    // Every workspace is added before a saved agent can take the one
    // heavy slot.
    let workspaces = ["first", "second"].map(|name| fixture.add(name));
    let mut paths = Vec::new();
    for (workspace, name) in workspaces.iter().zip(["first", "second"]) {
        save_waiter(&mut fixture, workspace, name, name == "second");
        paths.push(PathBuf::from(workspace["path"].as_str().unwrap()));
    }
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

#[test]
fn resume_without_a_terminal_or_host_is_refused_before_queuing() {
    let mut fixture = Fixture::with_config(Some(&format!(
        "{NO_BACKGROUND_HOST}[agents.profiles.waiter]\ncommand = ['sh', '-c', 'exit 0']\n"
    )));
    let workspace = fixture.add("stopped");
    let id = workspace["id"].as_str().unwrap();
    fixture.save_agent(id, "stopped-agent", r#"{"agent":"waiter","mode":"worker"}"#);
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
    assert!(fixture.saved_record(id, "stopped-agent").is_some());
}

fn save_waiter(fixture: &mut Fixture, workspace: &Value, name: &str, last: bool) {
    let id = workspace["id"].as_str().unwrap();
    if last {
        let last = format!(r#"{{"execution":"{name}-agent","agent":"waiter","mode":"worker"}}"#);
        fixture.save_last_session(id, &last);
    } else {
        let record = r#"{"agent":"waiter","mode":"worker"}"#;
        fixture.save_agent(id, &format!("{name}-agent"), record);
    }
}

const NO_BACKGROUND_HOST: &str =
    "[terminal]\ndefault_host = \"tmux\"\n[terminal.tmux]\nenabled = false\n";

#[test]
fn resume_queues_restores_that_start_as_agent_slots_free() {
    let mut fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'exit 0']\nresume_command = ['sh', '-c', 'trap \"exit 0\" TERM; touch restored; while :; do sleep 1; done']\n[cleanup.done]\nenabled = false\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    // Every workspace is added before a saved agent can take the one
    // heavy slot.
    let names = ["first", "second", "third", "finished"];
    let workspaces = names.map(|name| fixture.add(name));
    let (mut paths, mut numbers) = (Vec::new(), Vec::new());
    for (workspace, name) in workspaces.iter().zip(names) {
        numbers.push(workspace["number"].to_string());
        save_waiter(&mut fixture, workspace, name, name == "third");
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
    let cancelled = fixture.ok_from(
        fixture.command().current_dir(&paths[2]),
        &["queue", "cancel", "s."],
    );
    assert_eq!(cancelled["name"], "third", "{cancelled}");
    fixture.ok(&["queue", "start", &numbers[1]]);
    wait_until("the second restore", || paths[1].join("restored").exists());

    fixture.ok(&["stop", &fixture.id("first")]);
    fixture.ok(&["rm", "--wait", &fixture.id("first"), "--yes"]);
    wait_until("the second restore", || paths[1].join("restored").exists());
    let finished = fixture.space(&fixture.id("finished"));
    assert!(finished["completion"].is_object(), "{finished}");
    assert!(paths[3].is_dir() && !paths[3].join("restored").exists());
    fixture.ok(&["stop", "--all"]);
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue"])),
        serde_json::json!([])
    );
    assert!(!paths[2].join("restored").exists());
}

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

#[test]
fn a_branch_links_start_refuses_a_missing_branch_before_prompting() {
    let fixture = Fixture::new();
    fixture.add_github_origin();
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

#[test]
fn an_issue_start_refuses_a_workspace_that_cannot_reopen_before_prompting() {
    let fixture = Fixture::with_config(Some(WORKTREE_AT_START));
    fixture.add_github_origin();
    fixture.script_github(&github_issue(37, "Sort the queue", "Body."));
    let repo = fixture.repo.to_str().unwrap();
    fixture.ok(&[
        "config",
        "set",
        "machine.git_profiles.work.user.email",
        "work@example.invalid",
    ]);
    commit_resource_config(&fixture.repo, "git_profile = 'work'\n");
    git(&fixture.repo, &["config", "core.worktree", repo]);
    let failed = fixture.run(&support::fixture::stub_start(&[repo, "--issue", "37"]));
    assert!(!failed.status.success(), "{}", printed(&failed));
    let args = ["start", repo, "--mode", "worker", "--issue", "37"];
    fixture.assert_refused_before_prompting(&args, "is failed");
}

#[test]
fn a_copy_takes_a_numeric_repository_beside_a_branch() {
    let fixture = Fixture::new();
    let source = fixture.add("source");
    let id = source["id"].as_str().unwrap();
    let copy = fixture.started(&["1", "--copy", id, "--branch", "new"]);
    assert_eq!(copy["branch"], "new");
}

#[test]
fn an_existing_workspaces_start_without_an_agent_or_default_is_refused() {
    let fixture = Fixture::new();
    let workspace = fixture.add("owned");
    let id = workspace["id"].as_str().unwrap();

    let refused = fixture.run(&["start", "--in", id, "--here"]);

    assert!(!refused.status.success(), "{}", printed(&refused));
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("agents.default"),
        "{}",
        printed(&refused)
    );
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue"])),
        serde_json::json!([])
    );
}

#[test]
fn a_start_without_an_agent_queues_the_default_with_its_mode_and_task() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[agents]\ndefault = 'waiter'\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n",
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
