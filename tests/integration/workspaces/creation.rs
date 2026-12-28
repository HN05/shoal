use super::forge::{
    forge_origin, forgejo_issue, github_issue, github_open_items, github_pr, requested_urls,
    script_all, script_api,
};
use super::recovery::recovery_report;
use super::start::strip_shoal_arguments;
use super::*;
use rustix::process::{Pid, Signal};

#[test]
fn named_workspace_uses_committed_history_and_deletes_redundant_branch() {
    let fixture = Fixture::new();
    fs::write(fixture.repo.join("tracked"), "uncommitted source\n").unwrap();
    let workspace = fixture.add("fix-login");
    let path = Path::new(workspace["path"].as_str().unwrap());
    assert_eq!(path.file_name().unwrap(), "fix-login");
    assert_eq!(
        fs::read_to_string(path.join("tracked")).unwrap(),
        "committed\n"
    );
    fs::create_dir(path.join("ignored")).unwrap();
    fs::write(path.join("ignored/cache"), "disposable").unwrap();
    fixture.ok(&["rm", "--wait", &fixture.id("fix-login")]);
    assert!(!path.exists());
    assert_eq!(
        git(
            &fixture.repo,
            &[
                "for-each-ref",
                "--format=%(refname)",
                &format!("refs/heads/{}", workspace["branch"].as_str().unwrap())
            ]
        ),
        ""
    );
    assert_eq!(fixture.ok(&["list"]), serde_json::json!([]));
    assert_eq!(
        fs::read_to_string(fixture.repo.join("tracked")).unwrap(),
        "uncommitted source\n"
    );
}

#[test]
fn failed_creation_cannot_adopt_an_unrelated_worktree_at_its_reserved_path() {
    let fixture = Fixture::new();
    install_hook_script(
        fixture.repo.join("pre-remove.sh"),
        "touch \"$HOME/pre-remove-ran\"\n",
    );
    commit_resource_config(&fixture.repo, "hooks.pre_remove = 'pre-remove.sh'\n");
    let reserved = fixture.start_failing("reserved");
    let path = reserved.to_str().unwrap();
    git(&fixture.repo, &["worktree", "remove", "--force", path]);
    git(
        &fixture.repo,
        &[
            "worktree",
            "add",
            "-b",
            "unrelated",
            reserved.to_str().unwrap(),
            "main",
        ],
    );
    let report = recovery_report(&fixture, &["reserved", "--repair"]);
    assert_eq!(report[0]["directory"], "unverified");
    let removal = fixture.run(&["rm", "--wait", &fixture.id("reserved"), "--yes"]);
    assert!(!removal.status.success());
    assert!(reserved.exists());
    assert!(!fixture.root.path().join("pre-remove-ran").exists());
}

#[test]
fn add_issue_takes_the_repository_of_the_current_checkout_or_workspace() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.reviewer]\ncommand = ['printf', '%s', '{prompt}']\n[modes.worker]\nworktree = true\n",
    ));
    forge_origin(&fixture);
    let bin = fixture.root.path().join("issue-bin");
    script_api(
        fixture.root.path(),
        "repos/team/project/issues/12",
        &serde_json::json!({"number": 12, "title": "Clarify retries", "state": "open",
            "body": "", "labels": [], "pull_request": null}),
    );
    let path = format!(
        "{}:{}",
        bin.display(),
        support::runner_path().to_string_lossy()
    );
    let add = |cwd: &Path| {
        let output = fixture
            .command()
            .args([
                "--json", "start", "--wait", "--issue", "12", "--here", "--agent", "reviewer",
            ])
            .current_dir(cwd)
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        serde_json::from_str::<Value>(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap(),
        )
        .unwrap()
    };
    let created = add(&fixture.repo);
    assert_eq!(created["name"], "Clarify retries");
    assert_eq!(created["branch"], "12-clarify-retries");
    let workspace = PathBuf::from(created["path"].as_str().unwrap());
    assert_eq!(add(&workspace)["id"], created["id"]);
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
}

#[test]
fn an_agent_creates_copies_of_its_own_workspace_only() {
    let fixture = Fixture::new();
    fixture.add("parent");
    fixture.add("other");
    let parent = fixture.space(&fixture.id("parent")).clone();
    let path = PathBuf::from(parent["path"].as_str().unwrap());
    fs::write(path.join("untracked"), "work in progress\n").unwrap();
    for args in [&["--copy"][..], &["--copy", &fixture.id("parent")]] {
        let split = scoped_command(&fixture, "parent", &support::fixture::stub_start(args));
        assert!(split.status.success(), "{args:?}: {}", printed(&split));
        let child = support::fixture::first_json(&split.stdout);
        assert!(
            child["branch"].as_str().unwrap().starts_with("parent-copy"),
            "{child}"
        );
        assert_eq!(
            child["copied_from"]["workspace"]["id"], parent["id"],
            "{child}"
        );
        assert_eq!(child["parent"]["id"], parent["id"], "{child}");
        let copied = Path::new(child["path"].as_str().unwrap()).join("untracked");
        assert_eq!(fs::read_to_string(copied).unwrap(), "work in progress\n");
    }
    let refused = scoped_command(
        &fixture,
        "parent",
        &support::fixture::stub_start(&["--copy", &fixture.id("other")]),
    );
    assert!(!refused.status.success(), "{}", printed(&refused));
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 4);
}

#[test]
fn claude_worktree_hooks_split_and_finish_a_child_workspace() {
    let fixture = Fixture::with_config(Some("[cleanup.done]\nenabled = false\n"));
    let parent = fixture.add("parent");
    let hook = |command: &str, input: Value| scoped_hook(&fixture, "parent", command, input);
    let created = hook(
        "worktree-create",
        serde_json::json!({
            "hook_event_name": "WorktreeCreate",
            "name": "agent-a1b2",
            "cwd": parent["path"],
        }),
    );
    // Claude Code reads the last line as the worktree's path.
    let path = created.lines().last().unwrap();
    let child = fixture.space(&fixture.id("agent-a1b2"));
    assert_eq!(child["path"], path, "{created}");
    assert_eq!(child["parent"]["name"], "parent");
    assert!(child["completion"].is_null());
    hook(
        "worktree-remove",
        serde_json::json!({"hook_event_name": "WorktreeRemove", "worktree_path": path}),
    );
    assert!(!fixture.space(&fixture.id("agent-a1b2"))["completion"].is_null());
    hook(
        "worktree-remove",
        serde_json::json!({"hook_event_name": "WorktreeRemove", "worktree_path": path}),
    );
    hook(
        "worktree-remove",
        serde_json::json!({"worktree_path": parent["path"].as_str().unwrap().to_owned() + "-gone"}),
    );
}

#[test]
fn setup_commands_cannot_recursively_run_setup() {
    let fixture = Fixture::new();
    let setup = fixture.repo.join("setup.sh");
    install_test_script(&setup, "#!/bin/sh\nexit 0\n");
    commit_resource_config(&fixture.repo, "setup.command = 'setup.sh'\n");
    let worker = fixture.add("worker");
    let setup = Path::new(worker["path"].as_str().unwrap()).join("setup.sh");
    fs::write(
        &setup,
        format!("#!/bin/sh\n'{}' setup\n", support::shoal_binary()),
    )
    .unwrap();

    let output = fixture.run(&["setup", &fixture.id("worker")]);
    assert!(!output.status.success(), "{}", printed(&output));
}

#[test]
fn setup_continues_after_the_cli_that_started_it_exits() {
    let fixture = Fixture::new();
    let release = fixture.root.path().join("release-setup");
    install_test_script(
        fixture.repo.join("setup.sh"),
        format!(
            "#!/bin/sh\necho preparing\ntouch setup-started\nwhile [ ! -e '{}' ]; do sleep 0.1; done\ntouch setup-finished\n",
            release.display()
        ),
    );
    install_hook_script(fixture.repo.join("post-setup.sh"), "touch post-setup-ran\n");
    commit_resource_config(
        &fixture.repo,
        "setup.command = 'setup.sh'\nhooks.post_setup = 'post-setup.sh'\n",
    );
    let repo = fixture.repo.to_str().unwrap();
    fs::write(&release, "").unwrap();
    let output = fixture.run(
        &[
            &["--json"][..],
            &support::fixture::stub_start(&[repo, "--branch", "quick"]),
        ]
        .concat(),
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("preparing"),
        "{}",
        printed(&output)
    );
    fs::remove_file(&release).unwrap();
    let mut add = fixture
        .command()
        .args(
            [
                &["--json"][..],
                &support::fixture::stub_start(&[repo, "--branch", "slow"]),
            ]
            .concat(),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let path = wait_for("the slow workspace", || {
        let listed = fixture.ok(&["list"]);
        let slow = listed.as_array()?.iter().find(|w| w["name"] == "slow")?;
        Some(PathBuf::from(slow["path"].as_str()?))
    });
    wait_until("setup to start", || path.join("setup-started").exists());
    add.kill().unwrap();
    add.wait().unwrap();
    fs::write(&release, "").unwrap();
    wait_until("the post-setup hook to run", || {
        path.join("post-setup-ran").exists()
    });
    assert!(path.join("setup-finished").exists());
    assert_eq!(fixture.space(&fixture.id("slow"))["state"], "ready");
}

#[test]
fn an_operation_keeps_its_scope_after_the_execution_that_started_it_ends() {
    let fixture = Fixture::new();
    let release = fixture.root.path().join("release-setup");
    install_test_script(
        fixture.repo.join("setup.sh"),
        format!(
            "#!/bin/sh\ntouch setup-started\nwhile [ ! -e '{}' ]; do sleep 0.1; done\n",
            release.display()
        ),
    );
    install_hook_script(fixture.repo.join("post-setup.sh"), "touch post-setup-ran\n");
    commit_resource_config(
        &fixture.repo,
        "setup.command = 'setup.sh'\nhooks.post_setup = 'post-setup.sh'\n",
    );
    fs::write(&release, "").unwrap();
    let worker = fixture.add("worker");
    let path = PathBuf::from(worker["path"].as_str().unwrap());
    fs::remove_file(&release).unwrap();
    fs::remove_file(path.join("setup-started")).unwrap();
    fs::remove_file(path.join("post-setup-ran")).unwrap();
    // A scoped command reruns setup, drops its CLI and ends normally, so its
    // execution's end stops whatever still carries its identity.
    let command = format!(
        "'{}' setup {} >/dev/null 2>&1 & cli=$!; while [ ! -e '{}' ]; do sleep 0.1; done; kill -9 $cli",
        support::shoal_binary(),
        fixture.id("worker"),
        path.join("setup-started").display()
    );
    let output = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("worker"),
        "--",
        "sh",
        "-c",
        &command,
    ]);
    assert!(output.status.success(), "{}", printed(&output));
    fs::write(&release, "").unwrap();
    wait_until("the post-setup hook to run", || {
        path.join("post-setup-ran").exists()
    });
}

#[test]
fn interrupting_the_cli_during_the_pre_setup_hook_stops_setup_as_it_starts() {
    let fixture = Fixture::new();
    let started = fixture.root.path().join("pre-setup-started");
    let release = fixture.root.path().join("release-pre-setup");
    install_hook_script(
        fixture.repo.join("pre-setup.sh"),
        &format!(
            "touch '{}'\nwhile [ ! -e '{}' ]; do sleep 0.1; done\n",
            started.display(),
            release.display()
        ),
    );
    // Setup that ran on would outlast every wait below.
    install_test_script(
        fixture.repo.join("setup.sh"),
        "#!/bin/sh\nexec python3 -c 'import time; time.sleep(600)'\n",
    );
    commit_resource_config(
        &fixture.repo,
        "setup.command = 'setup.sh'\nhooks.pre_setup = 'pre-setup.sh'\n",
    );
    let mut add = fixture
        .command()
        .args(
            [
                &["--json"][..],
                &support::fixture::stub_start(&[
                    fixture.repo.to_str().unwrap(),
                    "--branch",
                    "gated",
                ]),
            ]
            .concat(),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = lines(add.stderr.take().unwrap());
    wait_until("the pre-setup hook to start", || started.exists());
    rustix::process::kill_process(Pid::from_child(&add), Signal::TERM).unwrap();
    // The worker says so once it is cancelled, before its setup listens for
    // signals.
    wait_until("the cancel to reach the worker", || {
        stderr
            .try_iter()
            .any(|line| line == "Operation cancelled; stopping its work")
    });
    fs::write(&release, "").unwrap();
    let status = wait_for("the CLI to stop", || add.try_wait().unwrap());
    assert!(!status.success());
    let status = fixture.space(&fixture.id("gated"));
    let status_usage = fixture.section(&fixture.id("gated"), "usage");
    assert_eq!(status["state"], "failed");
    assert_eq!(status_usage["executions"], serde_json::json!([]));
}

#[test]
fn interrupting_the_cli_stops_the_post_setup_hook_and_what_ignores_sigterm_below_it() {
    let fixture = Fixture::new();
    let pid_file = fixture.root.path().join("hook.pid");
    // The hook exits on SIGTERM; what it started does not.
    install_hook_script(
        fixture.repo.join("post-setup.sh"),
        &format!(
            "sh -c 'trap \"\" TERM; echo $$ > \"$0\"; exec python3 -c \"import time; time.sleep(60)\"' '{}' &\nwait\n",
            pid_file.display()
        ),
    );
    commit_resource_config(&fixture.repo, "hooks.post_setup = 'post-setup.sh'\n");
    let mut add = fixture
        .command()
        .args(
            [
                &["--json"][..],
                &support::fixture::stub_start(&[
                    fixture.repo.to_str().unwrap(),
                    "--branch",
                    "hooked",
                ]),
            ]
            .concat(),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid: u32 = wait_for("the hook to start", || {
        fs::read_to_string(&pid_file).ok()?.trim().parse().ok()
    });
    rustix::process::kill_process(Pid::from_child(&add), Signal::TERM).unwrap();
    let status = wait_for("the CLI to stop", || add.try_wait().unwrap());
    assert!(!status.success());
    wait_until("what the hook started to stop", || !process_running(pid));
    assert_eq!(fixture.space(&fixture.id("hooked"))["state"], "ready");
}

#[test]
fn add_uses_develop_as_the_repository_default() {
    let fixture = Fixture::new();
    git(&fixture.repo, &["branch", "-m", "develop"]);
    let author = upstream_remote(&fixture);
    let expected = git(&author, &["rev-parse", "HEAD"]);
    fixture.ok(&["repo", "sync", fixture.repo.to_str().unwrap()]);
    let workspace = fixture.add("henrik/8374-set-league-season-player-profile");
    assert_eq!(
        workspace["checkout"]["base"]["reference"],
        "refs/heads/develop"
    );
    assert_eq!(workspace["checkout"]["base"]["commit"], expected.trim());
    let name = workspace["name"].as_str().unwrap();
    assert_eq!(
        fixture.ok(&["rm", "--wait", &fixture.id(name)])["branch_deleted"],
        true
    );
}

#[test]
fn add_base_accepts_branches_tags_commits_and_revision_expressions() {
    let fixture = Fixture::new();
    let initial = git(&fixture.repo, &["rev-parse", "HEAD"]);
    git(&fixture.repo, &["checkout", "-b", "feature/source"]);
    fs::write(fixture.repo.join("source-only"), "base branch content\n").unwrap();
    git(&fixture.repo, &["add", "."]);
    git_with_identity(&fixture.repo, &["commit", "-m", "source change"]);
    let source = git(&fixture.repo, &["rev-parse", "HEAD"]);
    git_with_identity(&fixture.repo, &["tag", "-a", "v1", "-m", "release"]);
    git(
        &fixture.repo,
        &["update-ref", "refs/remotes/origin/topic", source.trim()],
    );
    git(&fixture.repo, &["checkout", "main"]);
    git(
        &fixture.repo,
        &["remote", "add", "origin", "/nonexistent/shoal-test-remote"],
    );
    git(
        &fixture.repo,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    for (index, (base, expected, reference)) in [
        (
            "feature/source",
            source.trim(),
            Some("refs/heads/feature/source"),
        ),
        (
            "refs/heads/feature/source",
            source.trim(),
            Some("refs/heads/feature/source"),
        ),
        ("v1", source.trim(), Some("refs/tags/v1")),
        (source.trim(), source.trim(), None),
        ("feature/source~1", initial.trim(), None),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("from-base-{index}");
        let workspace = fixture.started(&[
            fixture.repo.to_str().unwrap(),
            "--branch",
            &name,
            "--base",
            base,
        ]);
        let path = Path::new(workspace["path"].as_str().unwrap());
        assert_eq!(git(path, &["rev-parse", "HEAD"]).trim(), expected);
        assert_eq!(workspace["checkout"]["base"]["commit"], expected);
        assert_eq!(
            workspace["checkout"]["base"]["reference"],
            serde_json::json!(reference)
        );
        fs::write(path.join("tracked"), "workspace change\n").unwrap();
        let output = fixture.run(&["diff", &fixture.id(&name)]);
        assert!(output.status.success(), "{}", printed(&output));
        let diff = String::from_utf8(output.stdout).unwrap();
        assert!(diff.contains("workspace change"), "{diff}");
        assert!(!diff.contains("source-only"), "{diff}");
    }
    // A remote branch base is fetched first, so an unreachable remote stops
    // creation instead of starting from a stale tracking ref.
    let output = fixture.run(&support::fixture::stub_start(&[
        fixture.repo.to_str().unwrap(),
        "--branch",
        "from-remote",
        "--base",
        "origin/topic",
    ]));
    assert!(!output.status.success());
    let listed = fixture.ok(&["list"]);
    assert!(!listed.to_string().contains("from-remote"), "{listed}");
    assert_eq!(git(&fixture.repo, &["rev-parse", "main"]), initial);
    assert_eq!(git(&fixture.repo, &["rev-parse", "feature/source"]), source);
}

#[test]
fn add_fetches_a_remote_branch_base_before_creating_the_worktree() {
    let fixture = Fixture::new();
    let author = upstream_remote(&fixture);
    // Synced first, so the daemon's own syncs leave main where it is.
    fixture.ok(&["repo", "sync", fixture.repo.to_str().unwrap()]);
    let main = git(&fixture.repo, &["rev-parse", "main"]);
    git(&author, &["switch", "-c", "feature/api"]);
    for (index, contents) in ["first\n", "second\n"].into_iter().enumerate() {
        commit_file(&author, "api", contents);
        git(&author, &["push", "origin", "feature/api"]);
        let expected = git(&author, &["rev-parse", "HEAD"]);
        let name = format!("on-api-{index}");
        let workspace = fixture.started(&[
            fixture.repo.to_str().unwrap(),
            "--branch",
            &name,
            "--base",
            "origin/feature/api",
        ]);
        let path = Path::new(workspace["path"].as_str().unwrap());
        assert_eq!(git(path, &["rev-parse", "HEAD"]), expected);
        assert_eq!(
            workspace["checkout"]["base"]["reference"],
            "refs/remotes/origin/feature/api"
        );
        assert_eq!(workspace["checkout"]["base"]["commit"], expected.trim());
    }
    assert_eq!(git(&fixture.repo, &["rev-parse", "main"]), main);
}

#[test]
fn setup_cmd_resolves_worktree_paths_and_runs_before_agents() {
    let fixture = Fixture::new();
    let script = "setup 'literal' $name.sh";
    install_test_script(
        fixture.repo.join(script),
        r#"#!/bin/sh
printf 'setup output\n'
printf '%s' "$PWD" > setup-cwd
printf '%s' "$SHOAL_WORKSPACE" > setup-workspace
"$SHOAL_TEST_BIN" --json status > during-setup.json || exit 91
"$SHOAL_TEST_BIN" --json view s. > during-setup-overview.json || exit 92
"$SHOAL_TEST_BIN" --json view s./usage > during-setup-usage.json || exit 93
"#,
    );
    commit_resource_config(&fixture.repo, &format!("setup.command = {script:?}\n"));
    let bin = fixture.root.path().join("bin");
    install_test_script(
        bin.join("codex"),
        "#!/bin/sh\ntest -f setup-cwd || exit 92\nprintf agent > agent-started\n",
    );
    let output = fixture
        .command()
        .args([
            "--json",
            "start",
            "--wait",
            fixture.repo.to_str().unwrap(),
            "--branch",
            "prepared",
            "--here",
            "--agent",
            "codex",
        ])
        .env("SHOAL_TEST_BIN", support::shoal_binary())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let workspace: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(workspace["state"], "ready");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("setup output"),
        "{}",
        printed(&output)
    );
    let path = Path::new(workspace["path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(path.join("setup-cwd")).unwrap(),
        fs::canonicalize(path).unwrap().to_str().unwrap()
    );
    assert_eq!(
        fs::read_to_string(path.join("setup-workspace")).unwrap(),
        "prepared"
    );
    assert!(path.join("agent-started").exists());
    assert!(!fixture.repo.join("setup-cwd").exists());
    let during = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(path.join(name)).unwrap()).unwrap()
    };
    let line = &during("during-setup.json")["lines"][0]["line"];
    assert_eq!(line["status"], "preparing", "{line}");
    let overview = &details(&during("during-setup-overview.json"))[0];
    let setup = &overview["fields"]["worktree"]["setup"];
    assert_ne!(setup["state"], "finished", "{overview}");
    let usage = shown_section(&during("during-setup-usage.json"));
    assert_eq!(usage["executions"].as_array().unwrap().len(), 1, "{usage}");
}

#[test]
fn ignored_files_are_copied_before_setup_unless_turned_off() {
    let fixture = Fixture::new();
    fs::write(fixture.repo.join(".gitignore"), ".env\nlocal/\n").unwrap();
    install_test_script(
        fixture.repo.join("setup.sh"),
        "#!/bin/sh\ncat .env local/signing > setup-saw\n",
    );
    commit_resource_config(&fixture.repo, "setup.command = 'setup.sh'\n");
    fs::write(fixture.repo.join(".env"), "TOKEN=1\n").unwrap();
    fs::create_dir(fixture.repo.join("local")).unwrap();
    fs::write(fixture.repo.join("local/signing"), "team\n").unwrap();
    let workspace = fixture.started(&[fixture.repo.to_str().unwrap(), "--branch", "copied"]);
    assert_eq!(workspace["state"], "ready");
    let path = Path::new(workspace["path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(path.join("setup-saw")).unwrap(),
        "TOKEN=1\nteam\n"
    );

    fs::write(path.join(".env"), "TOKEN=2\n").unwrap();
    assert_eq!(
        fixture.ok(&["setup", &fixture.id("copied")])["state"],
        "ready"
    );
    assert_eq!(fs::read_to_string(path.join(".env")).unwrap(), "TOKEN=2\n");

    commit_resource_config(&fixture.repo, "setup.copy_ignored = false\n");
    let workspace = fixture.started(&[fixture.repo.to_str().unwrap(), "--branch", "uncopied"]);
    assert_eq!(workspace["state"], "ready");
    let path = Path::new(workspace["path"].as_str().unwrap());
    assert!(!path.join(".env").exists());
}

#[test]
fn ignored_files_are_copied_whatever_git_location_setup_inherits() {
    let fixture = Fixture::new();
    fs::write(fixture.repo.join(".gitignore"), ".env\n").unwrap();
    commit_resource_config(
        &fixture.repo,
        "[env]\nGIT_WORK_TREE = '{workspace_path}'\nGIT_DIR = '{workspace_path}/.git'\n",
    );
    fs::write(fixture.repo.join(".env"), "TOKEN=1\n").unwrap();
    let workspace = fixture.started(&[fixture.repo.to_str().unwrap(), "--branch", "copied"]);
    assert_eq!(workspace["state"], "ready");
    let path = Path::new(workspace["path"].as_str().unwrap());
    assert_eq!(fs::read_to_string(path.join(".env")).unwrap(), "TOKEN=1\n");
}

#[test]
fn work_setup_skip_accepts_a_failed_setup() {
    let fixture = Fixture::new();
    let script = fixture.root.path().join("setup.sh");
    install_test_script(
        &script,
        "#!/bin/sh\nprintf partial > setup-result\nexit 17\n",
    );
    let post_setup = fixture.root.path().join("post-setup.sh");
    install_hook_script(&post_setup, "printf done > post-setup\n");
    let input = fixture.root.path().join("local.toml");
    fs::write(
        &input,
        format!(
            "setup.command = {:?}\nhooks.post_setup = {:?}\n",
            script.to_str().unwrap(),
            post_setup.to_str().unwrap()
        ),
    )
    .unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &input);
    let output = fixture.run(&support::fixture::stub_start(&[
        fixture.repo.to_str().unwrap(),
        "--branch",
        "skipped",
    ]));
    assert!(!output.status.success());
    assert_eq!(fixture.space(&fixture.id("skipped"))["state"], "failed");

    let path = fixture.space(&fixture.id("skipped"))["path"].clone();
    assert!(
        !fixture
            .run(&["worktree", "add", "--adopt", path.as_str().unwrap()])
            .status
            .success()
    );
    assert_eq!(fixture.space(&fixture.id("skipped"))["state"], "failed");
    let skipped = fixture.ok(&["setup", &fixture.id("skipped"), "--skip"]);
    assert_eq!(skipped["state"], "ready");
    let path = Path::new(skipped["path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(path.join("setup-result")).unwrap(),
        "partial"
    );
    assert_eq!(fs::read_to_string(path.join("post-setup")).unwrap(), "done");
    let again = fixture.run(&["setup", &fixture.id("skipped"), "--skip"]);
    assert!(!again.status.success());
}

#[test]
fn setup_cmd_local_override_absolute_path_failure_and_retry() {
    let fixture = Fixture::new();
    commit_resource_config(&fixture.repo, "setup.command = 'must-not-run'\n");
    let script = fixture.root.path().join("system setup.sh");
    install_test_script(
        &script,
        "#!/bin/sh\nprintf partial > setup-result\nexit 17\n",
    );
    let input = fixture.root.path().join("local.toml");
    fs::write(
        &input,
        format!("setup.command = {:?}\n", script.to_str().unwrap()),
    )
    .unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &input);
    let bin = fixture.root.path().join("bin");
    install_test_script(
        bin.join("claude"),
        "#!/bin/sh\nprintf agent > agent-started\n",
    );
    let output = fixture.run(&[
        "--json",
        "start",
        "--wait",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "failed-setup",
        "--here",
        "--agent",
        "claude",
    ]);
    assert!(!output.status.success());
    let failed = fixture.space(&fixture.id("failed-setup"));
    assert_eq!(failed["state"], "failed");
    let usage = fixture.section(&fixture.id("failed-setup"), "usage");
    assert_eq!(usage["executions"], serde_json::json!([]));
    let report = recovery_report(&fixture, &["failed-setup"]);
    assert_eq!(report[0]["directory"], "valid");
    let issues = report[0]["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 1);
    let issue = issues[0].as_str().unwrap();
    assert!(issue.contains("setup failed (exit 17"), "{issue}");
    assert_eq!(fixture.space(&fixture.id("failed-setup")), failed);
    assert_ne!(
        fixture.overview(&fixture.id("failed-setup"))["fields"]["worktree"]["setup"]["state"],
        "finished"
    );
    let path = Path::new(failed["path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(path.join("setup-result")).unwrap(),
        "partial"
    );
    assert!(!path.join("agent-started").exists());
    assert!(
        !fixture
            .run(&[
                "run",
                "--workspace",
                &fixture.id("failed-setup"),
                "--",
                "true"
            ])
            .status
            .success()
    );
    fs::write(&script, "#!/bin/sh\nprintf complete > setup-result\n").unwrap();
    assert_eq!(
        fixture.ok(&["setup", &fixture.id("failed-setup")])["state"],
        "ready"
    );
    assert_eq!(
        fixture.overview(&fixture.id("failed-setup"))["fields"]["worktree"]["setup"]["state"],
        "finished"
    );
    assert_eq!(
        fs::read_to_string(path.join("setup-result")).unwrap(),
        "complete"
    );
}

pub(super) const WAITER: &str = "machine.max_heavy_agents = 1\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'printf agent > agent-started']\n";

fn failing_setup_fixture() -> Fixture {
    let fixture = Fixture::with_config(Some(WAITER));
    require_fix(&fixture);
    fixture
}

pub(super) fn require_fix(fixture: &Fixture) {
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let setup = fixture.repo.join("setup.sh");
    install_test_script(&setup, "#!/bin/sh\n[ -f fixed ]\n");
    commit_resource_config(&fixture.repo, "setup.command = 'setup.sh'\n");
}

pub(super) fn fail_setup(fixture: &Fixture, branch: &str) -> PathBuf {
    let repo = fixture.repo.to_str().unwrap();
    // Without a terminal the daemon queues the agent with the workspace, so
    // no follower leaves it waiting.
    let start = [
        "start", "--wait", repo, "--branch", branch, "--agent", "waiter",
    ];
    let output = fixture.run(&start);
    assert!(!output.status.success(), "{}", printed(&output));
    let failed = &fixture.space(&fixture.id(branch));
    assert_eq!(failed["state"], "failed", "{failed}");
    let path = PathBuf::from(failed["path"].as_str().unwrap());
    fs::write(path.join("fixed"), "").unwrap();
    path
}

#[test]
fn a_failed_setup_leaves_its_agent_waiting_until_setup_retries_it() {
    let fixture = failing_setup_fixture();
    let path = fail_setup(&fixture, "failing");
    let entries = support::queued_entries(fixture.ok(&["queue"]));
    assert_eq!(entries.as_array().unwrap().len(), 1, "{entries}");
    assert_eq!(entries[0]["state"], "queued", "{entries}");
    assert_eq!(entries[0]["blockers"], serde_json::json!(["its setup"]));

    fixture.ok(&["setup", &fixture.id("failing")]);
    let ready = &fixture.space(&fixture.id("failing"));
    assert_eq!(ready["state"], "ready", "{ready}");
    wait_until("the waiting agent start", || {
        path.join("agent-started").exists()
    });
}

#[test]
fn resume_refuses_a_failed_setup_naming_setup() {
    let fixture = failing_setup_fixture();
    fail_setup(&fixture, "failing");
    let repo = fixture.repo.to_str().unwrap();
    fixture.started(&[repo, "--branch", "plain", "--skip-setup"]);
    let refused = fixture.run(&["resume", &fixture.id("plain"), &fixture.id("failing")]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let failing = &fixture.space(&fixture.id("failing"));
    let error = String::from_utf8_lossy(&refused.stderr);
    let setup = format!("shoal setup s{}", failing["number"]);
    assert!(error.contains(&setup), "{error}");
    assert_eq!(failing["state"], "failed", "{failing}");
}

#[test]
fn restore_refuses_a_live_workspace_naming_resume() {
    let fixture = failing_setup_fixture();
    fail_setup(&fixture, "failing");
    let refused = fixture.run(&["restore", &fixture.id("failing"), "--no-resume"]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let number = fixture.space(&fixture.id("failing"))["number"].to_string();
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(
        error.contains(&format!("shoal resume s{number}")),
        "{error}"
    );
    let kept = &fixture.space(&fixture.id("failing"));
    assert_eq!(kept["state"], "failed", "{kept}");
}

#[test]
fn a_failed_setup_leaves_the_agent_waiting_after_its_cli_exited() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'printf agent > agent-started']\n",
    ));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let release = fixture.root.path().join("release-setup");
    install_test_script(
        fixture.repo.join("setup.sh"),
        format!(
            "#!/bin/sh\ntouch setup-started\nwhile [ ! -e '{}' ]; do sleep 0.1; done\nexit 3\n",
            release.display()
        ),
    );
    commit_resource_config(&fixture.repo, "setup.command = 'setup.sh'\n");
    let repo = fixture.repo.to_str().unwrap();
    let mut start = fixture
        .command()
        .args([
            "start", "--wait", repo, "--branch", "failing", "--agent", "waiter",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let path = wait_for("the failing workspace", || {
        let listed = fixture.ok(&["list"]);
        let failing = listed.as_array()?.iter().find(|w| w["name"] == "failing")?;
        Some(PathBuf::from(failing["path"].as_str()?))
    });
    wait_until("setup to start", || path.join("setup-started").exists());
    start.kill().unwrap();
    start.wait().unwrap();
    fs::write(&release, "").unwrap();
    wait_until("the agent to wait for setup", || {
        let entries = support::queued_entries(fixture.ok(&["queue"]));
        entries.as_array().is_some_and(|entries| {
            entries.len() == 1
                && entries[0]["state"] == "queued"
                && entries[0]["blockers"] == serde_json::json!(["its setup"])
        })
    });
}

#[test]
fn a_retry_that_fails_again_keeps_the_agent_waiting() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'printf agent > agent-started']\n",
    ));
    install_test_script(fixture.repo.join("setup.sh"), "#!/bin/sh\nexit 3\n");
    commit_resource_config(&fixture.repo, "setup.command = 'setup.sh'\n");
    let repo = fixture.repo.to_str().unwrap();
    let (output, transcript) = fixture.interactive(
        &[
            "start", "--wait", repo, "--branch", "failing", "--here", "--agent", "waiter",
        ],
        "r\n\n",
    );
    assert!(!output.status.success(), "{transcript}");
    let entries = support::queued_entries(fixture.ok(&["queue"]));
    assert_eq!(entries.as_array().unwrap().len(), 1, "{entries}");
    assert_eq!(entries[0]["state"], "queued", "{entries}");
    assert_eq!(entries[0]["blockers"], serde_json::json!(["its setup"]));
}

#[test]
fn a_retry_whose_post_setup_hook_fails_keeps_the_agent_waiting() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1\n[agents.profiles.waiter]\ncommand = ['sh', '-c', 'printf agent > agent-started']\n",
    ));
    install_test_script(
        fixture.repo.join("setup.sh"),
        "#!/bin/sh\n[ -f tried ] && exit 0\n: > tried\nexit 3\n",
    );
    install_hook_script(fixture.repo.join("post-setup.sh"), "exit 4\n");
    commit_resource_config(
        &fixture.repo,
        "setup.command = 'setup.sh'\nhooks.post_setup = 'post-setup.sh'\n",
    );
    let repo = fixture.repo.to_str().unwrap();
    let (output, transcript) = fixture.interactive(
        &[
            "start", "--wait", repo, "--branch", "failing", "--here", "--agent", "waiter",
        ],
        "r\n",
    );
    assert!(!output.status.success(), "{transcript}");
    let ready = &fixture.space(&fixture.id("failing"));
    assert_eq!(ready["state"], "ready", "{ready}");
    let entries = support::queued_entries(fixture.ok(&["queue"]));
    assert_eq!(entries.as_array().unwrap().len(), 1, "{entries}");
    assert_eq!(entries[0]["blockers"], serde_json::json!(["its setup"]));
    let path = Path::new(ready["path"].as_str().unwrap());
    assert!(!path.join("agent-started").exists());
}

#[test]
fn setup_failure_prompt_ignores_or_deletes_only_new_workspace() {
    let fixture = Fixture::new();
    fixture.add("existing");
    install_hook_script(
        fixture.repo.join("post-setup.sh"),
        "printf hook > hook-ran\n",
    );
    commit_resource_config(
        &fixture.repo,
        "setup.command = 'missing-script'\nhooks.post_setup = 'post-setup.sh'\n",
    );
    let bin = fixture.root.path().join("bin");
    install_test_script(
        bin.join("codex"),
        "#!/bin/sh\nprintf agent > agent-started\n",
    );
    install_test_script(bin.join("zmx"), PASSTHROUGH_ZMX);
    let (ignored, transcript) = fixture.interactive(
        &[
            "start",
            "--wait",
            fixture.repo.to_str().unwrap(),
            "--branch",
            "ignored",
            "--agent",
            "codex",
        ],
        "i\n",
    );
    assert!(ignored.status.success(), "{transcript}");
    assert_eq!(fixture.space(&fixture.id("ignored"))["state"], "ready");
    assert_ne!(
        fixture.overview(&fixture.id("ignored"))["fields"]["worktree"]["setup"]["state"],
        "finished"
    );
    let ignored_path = fixture.space(&fixture.id("ignored"))["path"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(Path::new(&ignored_path).join("hook-ran").exists());
    wait_until("the waiting agent start", || {
        Path::new(&ignored_path).join("agent-started").exists()
    });
    let (deleted, transcript) = fixture.interactive(
        &support::fixture::stub_start(&[
            fixture.repo.to_str().unwrap(),
            "--branch",
            "deleted",
            "--mode",
            "worker",
        ]),
        "d\ny\n",
    );
    assert!(!deleted.status.success(), "{transcript}");
    assert!(
        !fixture
            .run(&["status", &fixture.id("deleted")])
            .status
            .success()
    );
    assert!(
        git(&fixture.repo, &["branch", "--list", "deleted"])
            .trim()
            .is_empty()
    );
    assert!(fixture.repo.is_dir());
    assert_eq!(fixture.space(&fixture.id("existing"))["state"], "ready");
    let (canceled, transcript) = fixture.interactive(
        &support::fixture::stub_start(&[
            fixture.repo.to_str().unwrap(),
            "--branch",
            "canceled",
            "--mode",
            "worker",
        ]),
        "\n",
    );
    assert!(!canceled.status.success(), "{transcript}");
    assert_eq!(fixture.space(&fixture.id("canceled"))["state"], "failed");
}

#[test]
fn setup_verification_failure_reports_survivor_and_keeps_work_without_prompting() {
    for json in [false, true] {
        let fixture = Fixture::new();
        let script = fixture.root.path().join("setup-survivor");
        install_test_script(
            &script,
            r#"#!/usr/bin/env python3
import subprocess, sys
from pathlib import Path
child = subprocess.Popen([sys.executable, '-c', 'import time; print("ready", flush=True); time.sleep(600)'], start_new_session=True,
    stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
assert child.stdout.readline() == b'ready\n'
Path('survivor-pid').write_text(str(child.pid))
Path('setup-result').write_text('complete')
"#,
        );
        commit_resource_config(
            &fixture.repo,
            &format!(
                "setup.command = {:?}\n[agents.profiles.pi]\ncommand = ['sh', '-c', 'touch agent-started']\n",
                script.to_str().unwrap()
            ),
        );
        let mut command = fixture.command();
        command.args([
            "start",
            "--wait",
            fixture.repo.to_str().unwrap(),
            "--branch",
            "survivor",
            "--agent",
            "pi",
        ]);
        if json {
            command.arg("--json");
        }
        let (output, transcript) = fixture.interactive_command(&mut command, "");
        let inspection = fixture.space(&fixture.id("survivor"));
        let path = Path::new(inspection["path"].as_str().unwrap());
        let pid = fs::read_to_string(path.join("survivor-pid")).unwrap();
        // Reap the test-owned survivor before making assertions about the
        // output, as the message says: stop, then skip the failed setup.
        let stopped = fixture.run(&["stop", &fixture.id("survivor"), "--yes"]);
        let skipped = fixture.run(&["setup", &fixture.id("survivor"), "--skip"]);
        assert!(stopped.status.success(), "{}", printed(&stopped));
        assert!(skipped.status.success(), "{}", printed(&skipped));
        assert_eq!(fixture.space(&fixture.id("survivor"))["state"], "ready");
        assert!(!output.status.success(), "{transcript}");
        assert_eq!(inspection["state"], "failed");
        assert_eq!(
            fs::read_to_string(path.join("setup-result")).unwrap(),
            "complete"
        );
        assert!(!path.join("agent-started").exists());
        assert!(transcript.contains(&format!("PID {pid}")), "{transcript}");
        assert!(!transcript.contains("[i]gnore"), "{transcript}");
    }
}

#[test]
fn setup_interruption_preserves_work_and_blocks_concurrent_execution() {
    let mut fixture = Fixture::new();
    install_test_script(
        fixture.repo.join("setup.sh"),
        "#!/bin/sh\necho installing\nprintf partial > setup-started\nwhile :; do sleep 1; done\n",
    );
    commit_resource_config(&fixture.repo, "setup.command = 'setup.sh'\n");
    let mut add = fixture
        .command()
        .args(
            [
                &["--json"][..],
                &support::fixture::stub_start(&[
                    fixture.repo.to_str().unwrap(),
                    "--branch",
                    "interrupted",
                ]),
            ]
            .concat(),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let path = fixture
        .shoal_dir()
        .join("repo-with---quotes----literal/interrupted");
    wait_until("setup to start", || {
        if path.join("setup-started").exists() {
            return true;
        }
        assert!(add.try_wait().unwrap().is_none());
        false
    });
    assert_eq!(
        fixture.space(&fixture.id("interrupted"))["state"],
        "preparing"
    );
    assert!(
        !fixture
            .run(&[
                "run",
                "--workspace",
                &fixture.id("interrupted"),
                "--",
                "true"
            ])
            .status
            .success()
    );
    let shown = fixture.root.path().join("followed-setup");
    let mut follower = fixture
        .command()
        .args(["setup", &fixture.id("interrupted")])
        .stdin(Stdio::null())
        .stdout(fs::File::create(&shown).unwrap())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("a second setup to follow the one that runs", || {
        assert!(follower.try_wait().unwrap().is_none());
        fs::read_to_string(&shown).unwrap().contains("installing")
    });
    // Signal the CLI, which interrupts the setup's wrapper so it can stop its
    // recorded process group and report failure.
    rustix::process::kill_process(Pid::from_child(&add), Signal::TERM).unwrap();
    let status = wait_for("setup to stop", || add.try_wait().unwrap());
    assert!(!status.success());
    let followed = wait_for("the second setup to end", || follower.try_wait().unwrap());
    assert!(!followed.success());
    let inspection = fixture.space(&fixture.id("interrupted"));
    let inspection_usage = fixture.section(&fixture.id("interrupted"), "usage");
    assert_eq!(inspection["state"], "failed");
    assert_eq!(inspection_usage["executions"], serde_json::json!([]));
    fixture.restart();
    assert_eq!(fixture.space(&fixture.id("interrupted"))["state"], "failed");
    assert!(path.join("setup-started").exists());
    fixture.ok(&["rm", "--wait", &fixture.id("interrupted"), "--yes"]);
    assert!(!path.exists());
}

#[test]
fn add_from_issue_reads_the_forge_and_passes_context_to_agents() {
    let fixture = Fixture::with_config(Some(WORKTREE_AT_START));
    let bin = fixture.root.path().join("issue-bin");
    for tool in ["codex", "claude"] {
        let script = bin.join(tool);
        install_test_script_with_mode(
            &script,
            "#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$AGENT_ARGS\"\n",
            0o700,
        );
    }
    install_fake_agents(&fixture, &["codex", "claude"]);
    let agent_args = fixture.root.path().join("agent-args");
    let title = "Fix API timeout; $(false)";
    let body = "Reproduce with two clients.\nKeep the connection alive.";
    for (index, (host, agent, as_url)) in [
        ("github.com", "codex", false),
        ("github.com", "claude", true),
        ("forge.example", "codex", true),
        ("forge.example", "claude", false),
    ]
    .into_iter()
    .enumerate()
    {
        let number = index as u64 + 34;
        let url = format!("https://{host}/team/project/issues/{number}");
        let remote = format!("git@{host}:team/project.git");
        if index == 0 {
            git(&fixture.repo, &["remote", "add", "origin", &remote]);
        } else {
            git(&fixture.repo, &["remote", "set-url", "origin", &remote]);
        }
        let issue = match host {
            "github.com" => github_issue(number, title, body),
            _ => forgejo_issue(number, title, body),
        };
        script_all(fixture.root.path(), issue);
        let input = if as_url {
            url.clone()
        } else {
            number.to_string()
        };
        let output = fixture
            .command()
            .args([
                "--json",
                "start",
                "--wait",
                fixture.repo.to_str().unwrap(),
                "--base",
                "HEAD",
                "--issue",
                &input,
                "--here",
                "--agent",
                agent,
                "--",
                "--model",
                "test-model",
            ])
            .env("PATH", fixture.restricted_path(&bin))
            .env("AGENT_ARGS", &agent_args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let workspace: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(workspace["name"], title);
        assert_eq!(workspace["branch"], format!("{number}-fix-api-timeout"));
        assert_eq!(
            fixture.space(workspace["id"].as_str().unwrap())["links"]["issues"][0]["url"],
            url
        );
        let api = if host == "github.com" {
            "https://api.github.com"
        } else {
            "https://forge.example/api/v1"
        };
        let urls = requested_urls(fixture.root.path());
        assert!(
            urls.contains(&format!("{api}/repos/team/project/issues/{number}\n")),
            "{urls}"
        );
        let invocation = strip_shoal_arguments(&fs::read_to_string(&agent_args).unwrap(), '\0');
        let prompt = invocation.split('\0').next().unwrap();
        assert!(prompt.contains(title), "{prompt}");
        assert!(prompt.contains(&url), "{prompt}");
        for line in body.lines() {
            assert!(prompt.contains(&format!("\n  {line}\n")), "{prompt}");
        }
        assert!(
            invocation.contains("\0--model\0test-model\0"),
            "{invocation}"
        );
        assert_eq!(
            fixture.section(workspace["id"].as_str().unwrap(), "usage")["executions"],
            serde_json::json!([])
        );
    }
    let output = fixture
        .command()
        .args(
            [
                &["--json"][..],
                &support::fixture::stub_start(&[
                    fixture.repo.to_str().unwrap(),
                    "--branch",
                    "custom-issue-name",
                    "--base",
                    "HEAD",
                    "--issue",
                    "37",
                    "--yes",
                ]),
            ]
            .concat(),
        )
        .env("PATH", fixture.restricted_path(&bin))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let custom = support::fixture::first_json(&output.stdout);
    assert_eq!(custom["branch"], "custom-issue-name");
    assert_eq!(custom["name"], title);
}

#[test]
fn add_item_finds_the_repository_and_starts_the_default_agent() {
    let fixture = Fixture::with_config(Some(
        "agents.default = 'claude'\n[modes.worker]\nworktree = true\n",
    ));
    let other = fixture.root.path().join("other");
    git(
        &fixture.repo,
        &["clone", "-q", ".", other.to_str().unwrap()],
    );
    git(
        &other,
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com:team/other.git",
        ],
    );
    git(&other, &["config", "core.sshCommand", "false"]);
    fixture.ok(&["repo", "add", other.to_str().unwrap()]);
    fixture.add_github_origin();
    let bin = fixture.root.path().join("issue-bin");
    for tool in ["codex", "claude"] {
        let script = bin.join(tool);
        install_test_script_with_mode(
            &script,
            "#!/bin/sh\nprintf '%s\\0' \"$(basename \"$0\")\" \"$@\" > \"$AGENT_ARGS\"\n",
            0o700,
        );
    }
    install_fake_agents(&fixture, &["codex", "claude"]);
    let agent_args = fixture.root.path().join("agent-args");
    let body = "Paste the URL and go.";
    for (number, agent, expected) in [
        (41, None, "claude"),
        (42, Some("codex"), "codex"),
        (43, None, "codex"),
        (45, None, "codex"),
        (46, None, "codex"),
        (47, None, "codex"),
    ] {
        if number == 43 {
            fs::write(
                fixture.repo.join(".shoal.toml"),
                "agents.default = 'codex'\n",
            )
            .unwrap();
            git(&fixture.repo, &["add", ".shoal.toml"]);
            git_with_identity(&fixture.repo, &["commit", "-q", "-m", "default agent"]);
        }
        script_all(
            fixture.root.path(),
            github_issue(number, "Paste an issue", body),
        );
        let url = format!("https://github.com/team/project/issues/{number}");
        let number_input = number.to_string();
        let input = if number >= 45 { &number_input } else { &url };
        let mut args = vec![
            "--json", "start", "--wait", input, "--base", "HEAD", "--here",
        ];
        if number == 47 {
            args.extend(["--repo", fixture.repo.to_str().unwrap()]);
        }
        if let Some(agent) = agent {
            args.extend(["--agent", agent]);
        }
        args.extend(["--", "--model", "test-model"]);
        let cwd = match number {
            45 => fixture.repo.join("nested"),
            46 => PathBuf::from(
                fixture.space(&fixture.id("Paste an issue"))["path"]
                    .as_str()
                    .unwrap(),
            )
            .join("nested"),
            _ => other.clone(),
        };
        fs::create_dir_all(&cwd).unwrap();
        let output = fixture
            .command()
            .args(&args)
            .current_dir(cwd)
            .env("PATH", fixture.restricted_path(&bin))
            .env("AGENT_ARGS", &agent_args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let workspace: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(workspace["name"], "Paste an issue");
        assert_eq!(workspace["branch"], format!("{number}-paste-issue"));
        let urls = requested_urls(fixture.root.path());
        assert!(
            urls.contains(&format!(
                "https://api.github.com/repos/team/project/issues/{number}\n"
            )),
            "{urls}"
        );
        let invocation = strip_shoal_arguments(&fs::read_to_string(&agent_args).unwrap(), '\0');
        let mut parts = invocation.split('\0');
        assert_eq!(parts.next(), Some(expected));
        let prompt = parts.next().unwrap();
        assert!(prompt.contains(&url) && prompt.contains(body), "{prompt}");
        assert!(
            invocation.contains("\0--model\0test-model\0"),
            "{invocation}"
        );
        assert_eq!(
            fixture.section(workspace["id"].as_str().unwrap(), "usage")["executions"],
            serde_json::json!([])
        );
    }
}

#[test]
fn issue_number_picks_a_repository_before_lookup_interactively() {
    let fixture = Fixture::with_config(Some("agents.default = 'claude'\n"));
    fixture.add_github_origin();
    let bin = fixture.root.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    install_fake_agents(&fixture, &["claude"]);
    install_test_script(bin.join("fzf"), "#!/bin/sh\nhead -n 1\n");
    let (output, transcript) =
        fixture.interactive(&["start", "--wait", "103", "--base", "HEAD"], "");
    assert!(
        !output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    assert!(
        transcript.contains("GET repos/team/project/issues/103"),
        "{transcript}"
    );
    assert_eq!(fixture.ok(&["list"]), serde_json::json!([]));
}

#[test]
fn issue_lookup_errors_never_create_a_workspace() {
    let fixture = Fixture::new();
    git(
        &fixture.repo,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/team/project.git",
        ],
    );
    let bin = fixture.root.path().join("issue-bin");
    fs::create_dir(&bin).unwrap();
    let git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file() && path.metadata().unwrap().permissions().mode() & 0o111 != 0)
        .unwrap()
        .canonicalize()
        .unwrap();
    std::os::unix::fs::symlink(git, bin.join("git")).unwrap();
    // Agents are checked before the issue lookup these cases exercise.
    install_test_script_with_mode(bin.join("codex"), "#!/bin/sh\n", 0o700);
    let issue = "GET repos/team/project/issues/4";
    for (input, answer, diagnostic) in [
        (
            "4",
            Some(serde_json::json!({"status": 403, "body": {"message": "login-required"}})),
            "login-required",
        ),
        (
            "4",
            Some(serde_json::json!({"body": "bad-json"})),
            "invalid JSON response",
        ),
        (
            "https://github.com/other/project/issues/4",
            None,
            "different repository",
        ),
    ] {
        if let Some(answer) = answer {
            fixture.script_github(&serde_json::Map::from_iter([(issue.to_owned(), answer)]));
        }
        let output = fixture
            .command()
            .args([
                "start",
                "--wait",
                fixture.repo.to_str().unwrap(),
                "--base",
                "HEAD",
                "--issue",
                input,
            ])
            .env("PATH", &bin)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{}",
            printed(&output)
        );
        assert_eq!(fixture.ok(&["list"]), serde_json::json!([]));
    }
    let found = serde_json::json!({"state": "open", "number": 4, "title": "Four", "body": "", "labels": []});
    let mut responses = serde_json::Map::new();
    for repository in ["team/project", "team/other"] {
        responses.insert(
            format!("GET repos/{repository}/issues/4"),
            serde_json::json!({ "body": found }),
        );
        responses.insert(
            format!("GET repos/{repository}/issues/4/dependencies/blocked_by?per_page=100&page=1"),
            serde_json::json!({"body": []}),
        );
    }
    fixture.script_github(&responses);
    for (args, diagnostic) in [
        (
            vec![
                "start",
                "--wait",
                "--issue",
                "https://github.com/team/other/issues/4",
            ],
            "shoal repo add",
        ),
        (vec!["start", "--wait", "--issue", "4"], "pass --repo"),
        (
            vec![
                "start",
                "--wait",
                "https://github.com/team/project/issues/4",
            ],
            "no agent selected",
        ),
        (
            vec!["start", "--wait", "4", "--agent", "codex"],
            "pass --repo",
        ),
        (
            vec![
                "start",
                "--wait",
                fixture.repo.to_str().unwrap(),
                "--issue",
                "not-an-issue",
                "--agent",
                "codex",
            ],
            "is not a selector",
        ),
        (
            vec![
                "start",
                "--wait",
                "0",
                "--repo",
                fixture.repo.to_str().unwrap(),
                "--agent",
                "codex",
            ],
            "must be positive",
        ),
        (
            vec![
                "start", "--wait", "4", "--repo", "unknown", "--agent", "codex",
            ],
            "not registered",
        ),
        (
            vec![
                "start",
                "--wait",
                "https://github.com/team/other/issues/4",
                "--repo",
                fixture.repo.to_str().unwrap(),
                "--agent",
                "codex",
            ],
            "different repository",
        ),
        (
            vec![
                "start",
                "--wait",
                "https://github.com/team/other/issues/4",
                "--agent",
                "codex",
            ],
            "shoal repo add",
        ),
        (
            vec![
                "start",
                "--wait",
                fixture.repo.to_str().unwrap(),
                "--issue",
                "https://github.com/team/project/pull/4",
                "--agent",
                "codex",
            ],
            "/issues/<number>",
        ),
    ] {
        let output = fixture
            .command()
            .args(&args)
            .env("PATH", &bin)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{}",
            printed(&output)
        );
        assert_eq!(fixture.ok(&["list"]), serde_json::json!([]));
    }
}

#[test]
fn issues_reopen_their_branch_and_report_conflicts_before_picking_an_agent() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.pi]\ncommand = ['sh', '-c', 'exit 0']\n[modes.worker]\nworktree = true\n",
    ));
    fixture.add_github_origin();
    fixture.script_github(&github_issue(34, "Fix API timeout", ""));
    let repo = fixture.repo.to_str().unwrap();
    let issue = [
        "start", "--wait", "34", "--repo", repo, "--here", "--agent", "pi",
    ];
    let branch = "34-fix-api-timeout";
    let branches = |fixture: &Fixture| -> Vec<Value> {
        fixture
            .ok(&["list"])
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["branch"].clone())
            .collect()
    };
    let created = fixture.ok(&[&issue[..], &["--base", "HEAD"]].concat());
    let reopened = fixture.ok(&issue);
    assert_eq!(reopened["id"], created["id"]);
    assert_eq!(branches(&fixture), [branch]);

    let path = Path::new(created["path"].as_str().unwrap());
    commit_file(path, "work", "work\n");
    fixture.ok(&["rm", "--wait", created["id"].as_str().unwrap(), "--yes"]);
    let elsewhere = fixture.root.path().join("elsewhere");
    git(
        &fixture.repo,
        &["worktree", "add", "-q", elsewhere.to_str().unwrap(), branch],
    );
    let output = fixture.run(&issue[..4]);
    assert!(!output.status.success());
    assert!(branches(&fixture).is_empty());

    git(
        &fixture.repo,
        &["worktree", "remove", elsewhere.to_str().unwrap()],
    );
    fixture.ok(&issue);
    assert_eq!(branches(&fixture), [branch]);
}

#[test]
fn add_existing_branch_runs_setup_once_and_keeps_scoped_callers_to_their_tree() {
    let fixture = Fixture::new();
    install_test_script(
        fixture.repo.join("setup"),
        "#!/bin/sh\necho setup >> runs\n",
    );
    let post = fixture.id("post");
    install_hook_script(fixture.repo.join(&post), &format!("echo {post} >> runs\n"));
    fs::write(
        fixture.repo.join(".shoal.toml"),
        "setup.command = './setup'\nhooks.post_setup = './post'\n",
    )
    .unwrap();
    git(&fixture.repo, &["add", "."]);
    git_with_identity(&fixture.repo, &["commit", "-m", "hooks"]);
    git(&fixture.repo, &["branch", "coworker"]);
    let args = [fixture.repo.to_str().unwrap(), "--branch", "coworker"];
    let opened = fixture.started(&args);
    let path = Path::new(opened["path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(path.join("runs")).unwrap(),
        "setup\npost\n"
    );
    let reopened = fixture.started(&[&args[..], &["--replace"]].concat());
    assert_eq!(opened["id"], reopened["id"]);
    assert_eq!(
        fs::read_to_string(path.join("runs")).unwrap(),
        "setup\npost\n"
    );
    fixture.add("elsewhere");
    let output = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("coworker"),
        "--",
        support::shoal_binary(),
        "start",
        "--wait",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "elsewhere",
    ]);
    assert!(!output.status.success());
    let elsewhere = fixture.space(&fixture.id("elsewhere"));
    assert_eq!(elsewhere["parent"], serde_json::json!(SpaceRef::root()));
    for flag in [["--base", "HEAD"], ["--issue", "7"]] {
        let output = fixture.run(&support::fixture::stub_start(&[&args[..], &flag].concat()));
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("--in does"), "{flag:?}: {error}");
    }
}

#[test]
fn interactive_add_picks_existing_branch_and_reopens_workspace() {
    let fixture = Fixture::new();
    git(&fixture.repo, &["branch", "coworker/topic"]);
    let bin = fixture.root.path().join("bin");
    let picker = bin.join("fzf");
    install_test_script(
        &picker,
        "#!/bin/sh\nawk -F '\\t' '$2 == \"Use an existing branch\" || $1 == \"coworker/topic\" {print}'\n",
    );
    let directive = fixture.root.path().join("destination");
    for answer in ["", "p\n"] {
        let start = [fixture.repo.to_str().unwrap(), "--mode", "worker"];
        let (output, transcript) = fixture.interactive_command(
            fixture
                .command()
                .env("SHOAL_SHELL_DIRECTIVE", &directive)
                .args(support::fixture::stub_start(&start)),
            answer,
        );
        assert!(output.status.success(), "{transcript}");
        let workspace = fixture.space(&fixture.id("coworker/topic"));
        assert_eq!(
            fs::read_to_string(&directive).unwrap().trim(),
            workspace["path"].as_str().unwrap()
        );
    }
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
}

#[test]
fn interactive_add_picks_an_open_issue_or_pull_request() {
    let fixture = Fixture::new();
    fixture.add("topic");
    fixture.add_github_origin();
    // An existing branch avoids refreshing the default branch from GitHub.
    git(&fixture.repo, &["branch", "34-fix-api-timeout"]);
    // The agent's start reads the PR it starts on.
    let mut responses = github_pr(7, "topic");
    responses.extend(github_open_items(
        &[(34, "Fix API timeout"), (35, "Other")],
        &[(7, "Topic")],
    ));
    responses.extend(github_issue(34, "Fix API timeout", ""));
    fixture.script_github(&responses);
    let picker = fixture.root.path().join("bin/fzf");
    let directive = fixture.root.path().join("destination");
    let add = |choice: &str, item: &str| {
        install_test_script(
            &picker,
            format!(
                "#!/bin/sh\nawk -F '\\t' '$2 == \"{choice}\" || $2 ~ /^(i|pr){item} / {{print}}'\n"
            ),
        );
        fixture.interactive_command(
            fixture
                .command()
                .env("SHOAL_SHELL_DIRECTIVE", &directive)
                .args(support::fixture::stub_start(&[
                    fixture.repo.to_str().unwrap(),
                    "--mode",
                    "worker",
                ])),
            "",
        )
    };
    let (output, transcript) = add("Use an issue", "34");
    assert!(output.status.success(), "{} {transcript}", printed(&output));
    let issue = fixture.space(&fixture.id("Fix API timeout"));
    assert_eq!(
        issue["links"]["issues"][0]["url"],
        "https://github.com/team/project/issues/34"
    );
    let (output, transcript) = add("Use a pull request", "7");
    assert!(output.status.success(), "{} {transcript}", printed(&output));
    assert_eq!(
        fs::read_to_string(&directive).unwrap().trim(),
        fixture.space(&fixture.id("topic"))["path"]
            .as_str()
            .unwrap()
    );
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 2);

    fixture.script_github(&github_open_items(&[], &[]));
    let (output, transcript) = add("Use a pull request", "7");
    assert!(!output.status.success(), "{transcript}");
}

pub(crate) fn issue_fixture(host: &str) -> Fixture {
    let fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    git(&fixture.repo, &["config", "protocol.allow", "never"]);
    git(
        &fixture.repo,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    git(
        &fixture.repo,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://{host}/team/repo"),
        ],
    );
    // The agent's start reads the issue's discussion.
    let reads: &[&str] = match host {
        "github.com" => &[
            "dependencies/blocked_by?per_page=100&page=1",
            "dependencies/blocking?per_page=100&page=1",
            "comments?per_page=100&page=1",
            "reactions?per_page=100&page=1",
        ],
        _ => &["comments?limit=50&page=1"],
    };
    for read in reads {
        let path = format!("repos/team/repo/issues/316/{read}");
        script_api(fixture.root.path(), &path, &serde_json::json!([]));
    }
    write_issue_state(&fixture, "Open");
    fixture.started(&[
        fixture.repo.to_str().unwrap(),
        "--branch",
        "issue-work",
        "--issue",
        "316",
        "--base",
        "HEAD",
        "--name",
        "issue-work",
    ]);
    fixture
}

#[test]
fn a_new_workspace_is_named_by_name_else_its_issue_else_its_branch() {
    let fixture = issue_fixture("github.com");
    let repo = fixture.repo.to_str().unwrap();
    let named = &fixture.space(&fixture.id("issue-work"));
    assert_eq!(named["branch"], "issue-work", "{named}");
    let plain = fixture.started(&[repo, "--branch", "fix/login", "--base", "HEAD"]);
    assert_eq!(plain["name"], "fix/login");
    assert!(
        plain["path"].as_str().unwrap().ends_with("/fix-login"),
        "{plain}"
    );
    let typed = fixture.started(&[
        repo,
        "--branch",
        "typed",
        "--base",
        "HEAD",
        "--name",
        "  Login   retries ",
    ]);
    assert_eq!(typed["name"], "Login retries");
    for refused in ["a\u{202e}b", "two\nlines", &"x".repeat(41)] {
        let output = fixture.run(&support::fixture::stub_start(&[
            repo, "--branch", "refused", "--base", "HEAD", "--name", refused,
        ]));
        assert!(
            !output.status.success(),
            "{refused:?}: {}",
            printed(&output)
        );
    }
}

fn write_issue_state(fixture: &Fixture, state: &str) {
    let response = serde_json::json!({"number":316,"title":"Issue","body":"context",
        "state":state.to_lowercase(),"labels":[],"pull_request":null});
    script_api(fixture.root.path(), "repos/team/repo/issues/316", &response);
}

#[test]
fn already_closed_issues_are_rejected_before_creating_workspaces() {
    for host in ["github.com", "forge.example"] {
        let fixture = issue_fixture(host);
        write_issue_state(&fixture, "Closed");
        let before = fixture.ok(&["list"]);
        let output = fixture.run(&support::fixture::stub_start(&[
            fixture.repo.to_str().unwrap(),
            "--branch",
            "closed-work",
            "--issue",
            "316",
            "--base",
            "HEAD",
        ]));
        assert!(!output.status.success());
        assert_eq!(fixture.ok(&["list"]), before);
    }
}

#[test]
fn an_apps_creation_rejects_a_closed_issue_before_creating_a_workspace() {
    use shoal_client::preparation::{self, NewWorkspace};
    use shoal_protocol::protocol::operations::WorkspaceStart;
    let runtime = tokio::runtime::Runtime::new().unwrap();
    {
        let fixture = issue_fixture("github.com");
        write_issue_state(&fixture, "Closed");
        let before = fixture.ok(&["list"]);
        let app = fixture.connector();
        let create = NewWorkspace {
            base: Some("HEAD".into()),
            issue: Some("316".parse().unwrap()),
            ..NewWorkspace::new(
                fixture.repo.to_str().unwrap().into(),
                WorkspaceStart::Name("closed-work".into()),
            )
        };
        let refused = runtime.block_on(preparation::start(&app, create, None));
        assert!(refused.is_err(), "expected a refusal: {refused:?}");
        assert_eq!(fixture.ok(&["list"]), before);
    }
}

#[test]
fn an_apps_workspace_on_an_issue_takes_its_title_without_a_name() {
    use shoal_client::preparation::{self, NewWorkspace};
    use shoal_protocol::protocol::operations::WorkspaceStart;
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let fixture = issue_fixture("github.com");
    write_issue_state(&fixture, "Open");
    let app = fixture.connector();
    let create = NewWorkspace {
        base: Some("HEAD".into()),
        issue: Some("316".parse().unwrap()),
        claim: shoal_protocol::links::issue::Claim::Shared,
        ..NewWorkspace::new(
            fixture.repo.to_str().unwrap().into(),
            WorkspaceStart::Name("app-work".into()),
        )
    };

    let started = runtime
        .block_on(preparation::start(&app, create, None))
        .unwrap();

    assert_eq!(started.workspace.name, "Issue");
    assert_eq!(
        started.workspace.branch().map(|b| b.as_str()),
        Some("app-work")
    );
}

#[test]
fn an_apps_agent_keeps_waiting_for_a_failed_setup_until_a_hook_passes_there() {
    use shoal_client::{
        operations::{self, Followed, Following},
        preparation::{self, NewWorkspace},
    };
    use shoal_protocol::{
        protocol::operations::{
            OperationRef, OperationSpec, Preparation, QueuedLaunch, WorkspaceStart,
        },
        space_names::SpaceSelector,
    };
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.waiter]\ncommand = ['sh', '-c', 'printf agent > agent-started']\n",
    ));
    install_test_script(fixture.repo.join("setup.sh"), "#!/bin/sh\n[ -f fixed ]\n");
    install_hook_script(fixture.repo.join("post-setup.sh"), "[ -f hooked ]\n");
    commit_resource_config(
        &fixture.repo,
        "setup.command = 'setup.sh'\nhooks.post_setup = 'post-setup.sh'\n",
    );
    let app = fixture.connector();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let follow = |operation: String| {
        runtime.block_on(async {
            let mut following = Following::open(&app, OperationRef::here(operation), 0)
                .await
                .unwrap();
            while let Followed::Event(_) = following.next().await.unwrap() {}
        })
    };
    let start = |start: WorkspaceStart, agent: Option<QueuedLaunch>| {
        let new = NewWorkspace {
            agent: agent.map(|agent| Box::new(agent.into())),
            ..NewWorkspace::new(fixture.repo.to_str().unwrap().into(), start)
        };
        let started = runtime
            .block_on(preparation::start(&app, new, None))
            .unwrap();
        follow(started.operation.unwrap());
        started.workspace
    };
    let blockers = || support::queued_entries(fixture.ok(&["queue"]))[0]["blockers"].clone();
    let launch = QueuedLaunch {
        now: true,
        ..QueuedLaunch::new("waiter".into())
    };
    let workspace = start(WorkspaceStart::Name("failing".into()), Some(launch));
    assert_eq!(blockers(), serde_json::json!(["its setup"]));

    fs::write(workspace.path.join("fixed"), "").unwrap();
    assert!(
        !fixture
            .run(&["setup", &fixture.id("failing")])
            .status
            .success()
    );
    start(
        WorkspaceStart::Workspace(SpaceSelector::id(&workspace.id)),
        None,
    );
    assert_eq!(blockers(), serde_json::json!(["its setup"]));
    let setup_only = OperationSpec::Prepare {
        worktree: None,
        workspace: SpaceSelector::id(&workspace.id),
        steps: Preparation {
            setup: true,
            ..Default::default()
        },
    };
    let started = runtime
        .block_on(operations::start(&app, setup_only, None))
        .unwrap();
    follow(started);
    assert_eq!(blockers(), serde_json::json!(["its setup"]));
    assert!(!workspace.path.join("agent-started").exists());
}

#[test]
fn an_app_follows_the_setup_of_a_workspace_it_creates() {
    use shoal_client::{
        operations::{Followed, Following},
        preparation::{self, NewWorkspace},
    };
    use shoal_protocol::{
        protocol::{
            ErrorCode,
            operations::{
                Ended, OperationRef, Outcome, Progress, StartedWorkspace, Step, WorkspaceStart,
            },
        },
        state::WorkspaceState,
    };
    let fixture = Fixture::new();
    // Setup waits for `go`, which the app writes only once it has read the
    // first line, so that line arrived while setup ran.
    install_test_script(
        fixture.repo.join("setup.sh"),
        "#!/bin/sh\necho setting up\ncase \"$PWD\" in *setup-fails) exit 3 ;; esac\ni=0\nwhile [ ! -e go ]; do i=$((i+1)); [ $i -lt 600 ] || exit 4; sleep 0.1; done\necho set up\n",
    );
    install_hook_script(
        fixture.repo.join("post-setup.sh"),
        "echo post-setup ran\ncase \"$PWD\" in *hook-fails) exit 5 ;; esac\n",
    );
    commit_resource_config(
        &fixture.repo,
        "setup.command = 'setup.sh'\nhooks.post_setup = 'post-setup.sh'\n",
    );
    let app = fixture.connector();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let start = |name: &str| {
        let create = NewWorkspace {
            base: Some("HEAD".into()),
            ..NewWorkspace::new(
                fixture.repo.to_str().unwrap().into(),
                WorkspaceStart::Name(name.into()),
            )
        };
        runtime
            .block_on(preparation::start(&app, create, None))
            .unwrap()
    };
    let follow = |started: &StartedWorkspace| {
        let go = started.workspace.path.join("go");
        runtime.block_on(async {
            let mut following = Following::open(&app, OperationRef::here(started.operation.clone().unwrap()), 0)
                .await
                .unwrap();
            let mut events = Vec::new();
            loop {
                match following.next().await.unwrap() {
                    Followed::Event(event) => {
                        if matches!(&event.progress, Progress::Output { line, .. } if line == "setting up")
                        {
                            fs::write(&go, "").unwrap();
                        }
                        events.push(event.progress);
                    }
                    Followed::Ended(ended) => return (events, ended),
                }
            }
        })
    };
    let lines = |events: &[Progress]| -> Vec<String> {
        events
            .iter()
            .filter_map(|progress| match progress {
                Progress::Output { line, .. } => Some(line.clone()),
                Progress::Step { .. } => None,
            })
            .collect()
    };

    let started = start("api");
    assert!(started.workspace.checkout.is_pending());
    assert_eq!(started.workspace.state, WorkspaceState::Preparing);
    let (events, ended) = follow(&started);
    let Ended::Succeeded(outcome) = ended else {
        panic!("expected the prepared workspace: {ended:?} after {events:?}");
    };
    let Outcome::Prepared(prepared) = *outcome else {
        panic!("expected the prepared workspace: {outcome:?}");
    };
    assert_eq!(prepared.workspace.state, WorkspaceState::Ready);
    let steps: Vec<Step> = events
        .iter()
        .filter_map(|progress| match progress {
            Progress::Step { step } => Some(*step),
            Progress::Output { .. } => None,
        })
        .collect();
    assert_eq!(
        steps,
        [
            Step::WorktreeStarted,
            Step::SetupStarted,
            Step::Ready,
            Step::PostSetupStarted,
            Step::PostSetupEnded
        ]
    );
    assert!(!prepared.workspace.checkout.is_pending());
    let lines = lines(&events);
    for line in ["setting up", "set up", "post-setup ran"] {
        assert!(lines.iter().any(|shown| shown == line), "{line}: {lines:?}");
    }

    for (name, code) in [
        ("setup-fails", ErrorCode::SetupFailed),
        ("hook-fails", ErrorCode::HookFailed),
    ] {
        let (events, ended) = follow(&start(name));
        let Ended::Failed(failure) = ended else {
            panic!("{name}: expected a failure: {ended:?} after {events:?}");
        };
        assert_eq!(failure.code(), code, "{name}: {failure:?}");
    }
}

#[test]
fn a_mode_without_a_branch_makes_a_workspace_at_a_commit() {
    let fixture = Fixture::new();
    fixture.add("parent");
    let main = git(&fixture.repo, &["rev-parse", "HEAD"]);
    let short = &main.trim()[..7];
    let top = fixture
        .command()
        .current_dir(&fixture.repo)
        .args(
            [
                &["--json"][..],
                &support::fixture::stub_start(&["--mode", "audit"]),
            ]
            .concat(),
        )
        .output()
        .unwrap();
    assert!(top.status.success(), "{}", printed(&top));
    let top = support::fixture::first_json(&top.stdout);
    assert_eq!(top["name"], format!("main at {short}"));
    assert_eq!(top["branch"], Value::Null);
    assert_eq!(top["at"]["commit"], main.trim());
    assert_eq!(top["at"]["made_for"], serde_json::json!({"ref": "main"}));
    assert_eq!(top["parent"], serde_json::json!(SpaceRef::root()));
    let path = top["path"].as_str().unwrap();
    assert_eq!(
        git(Path::new(path), &["branch", "--show-current"]).trim(),
        ""
    );
    let child = fixture.started(&["--mode", "audit", "--parent", &fixture.id("parent")]);
    assert_eq!(child["parent"]["name"], "parent");
    let below_root = fixture
        .command()
        .current_dir(&fixture.repo)
        .args(
            [
                &["--json"][..],
                &support::fixture::stub_start(&["--mode", "audit", "--parent", "0"]),
            ]
            .concat(),
        )
        .output()
        .unwrap();
    assert!(below_root.status.success(), "{}", printed(&below_root));
    let below_root: Value = serde_json::from_slice(&below_root.stdout).unwrap();
    assert_eq!(below_root["parent"], serde_json::json!(SpaceRef::root()));
    assert_eq!(child["name"], format!("main at {short}"));
    assert!(
        child["path"]
            .as_str()
            .unwrap()
            .ends_with(&format!("main-{short}-2"))
    );
    for args in [
        &["--mode", "audit", "--branch", "child"][..],
        &["--mode", "audit", "--issue", "4"],
    ] {
        let refused = fixture.run(&support::fixture::stub_start(args));
        assert!(!refused.status.success(), "{args:?}");
    }
}

#[test]
fn a_workspace_created_without_setup_skips_its_hooks_until_setup_runs() {
    let fixture = Fixture::new();
    let home = fixture.root.path();
    install_test_script(
        fixture.repo.join("setup.sh"),
        "#!/bin/sh\necho \"$SHOAL_WORKSPACE\" >> \"$HOME/setup-ran\"\n",
    );
    for (name, hook) in [
        ("post-setup.sh", "post-setup"),
        ("pre-remove.sh", "pre-remove"),
    ] {
        install_hook_script(
            fixture.repo.join(name),
            &format!("echo \"$SHOAL_WORKSPACE\" >> \"$HOME/{hook}-ran\"\n"),
        );
    }
    commit_resource_config(
        &fixture.repo,
        "setup.command = 'setup.sh'\nhooks.post_setup = 'post-setup.sh'\nhooks.pre_remove = 'pre-remove.sh'\n",
    );
    let ran = |hook: &str| fs::read_to_string(home.join(format!("{hook}-ran"))).unwrap_or_default();
    let repo = fixture.repo.to_str().unwrap();
    let skipped = fixture.started(&[repo, "--branch", "skipped", "--skip-setup"]);
    assert_eq!(skipped["state"], "ready");
    assert_eq!(skipped["setup_skipped"], true);
    let at_commit = fixture.started(&[
        "--mode",
        "audit",
        "--parent",
        &fixture.id("skipped"),
        "--skip-setup",
    ]);
    assert_eq!(at_commit["setup_skipped"], true);
    assert_eq!(
        (ran("setup"), ran("post-setup")),
        (String::new(), String::new())
    );
    fixture.ok(&["rm", "--wait", &fixture.id("skipped"), "--yes"]);
    assert_eq!(ran("pre-remove"), "");

    fixture.started(&[repo, "--branch", "later", "--skip-setup"]);
    let set_up = fixture.ok(&["setup", &fixture.id("later")]);
    assert_eq!(set_up["setup_skipped"], false);
    assert_eq!(
        (ran("setup"), ran("post-setup")),
        ("later\n".into(), "later\n".into())
    );
    fixture.ok(&["rm", "--wait", &fixture.id("later"), "--yes"]);
    assert_eq!(ran("pre-remove"), "later\n");
    commit_resource_config(&fixture.repo, "hooks.post_setup = 'post-setup.sh'\n");
    fixture.started(&[repo, "--branch", "hooked", "--skip-setup"]);
    let set_up = fixture.ok(&["setup", &fixture.id("hooked")]);
    assert_eq!(set_up["setup_skipped"], false);
    assert!(
        ran("post-setup").ends_with("hooked\n"),
        "{}",
        ran("post-setup")
    );
}

#[test]
fn branch_only_commands_refuse_a_workspace_at_a_commit() {
    let fixture = Fixture::new();
    fixture.add("parent");
    let created = fixture.started(&["--mode", "audit", "--parent", &fixture.id("parent")]);
    let name = created["name"].as_str().unwrap().to_owned();
    let path = PathBuf::from(created["path"].as_str().unwrap());
    let run = |args: &[&str]| {
        fixture
            .command()
            .current_dir(&path)
            .args(args)
            .output()
            .unwrap()
    };
    // `.` names the workspace the user's terminal is in.
    for args in [
        &["pr", "open", "-w", "."][..],
        &["merge", "-s", "."],
        &["branch", "rename", ".", "renamed"],
    ] {
        let output = run(args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{args:?}");
        assert!(stderr.contains("is at a commit"), "{args:?}: {stderr}");
    }
    // What needs no branch works there, its agent's ready mark and
    // completion included. Completion's cleanup may remove the workspace at
    // once, so what reads it runs before, and completion shows its own head.
    let head = git(&path, &["rev-parse", "HEAD"]).trim().to_owned();
    let diffed = fixture.run(&["diff", &fixture.id(&name)]);
    assert!(diffed.status.success(), "{}", printed(&diffed));
    for args in [
        &["run", "-w", ".", "--", "git", "rev-parse", "HEAD"][..],
        &["ready", "-s", "."],
    ] {
        let output = run(args);
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
    }
    let completion = fixture.ok_from(fixture.command().current_dir(&path), &["done", "."]);
    assert_eq!(completion["head"], head, "{completion}");
}

#[test]
fn a_workspace_at_a_commit_runs_its_own_agent_whose_commits_keep_it() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.worker]\ncommand = ['sh', '-c', 'echo agent > agent && git add agent && git -c user.name=A -c user.email=a@example.com commit -qm agent && git rev-parse HEAD > \"$HOME/agent-head\"', 'worker']\n",
    ));
    let created = fixture
        .command()
        .current_dir(&fixture.repo)
        .args(
            [
                &["--json"][..],
                &support::fixture::stub_start(&["--mode", "audit"]),
            ]
            .concat(),
        )
        .output()
        .unwrap();
    assert!(created.status.success(), "{}", printed(&created));
    let created = support::fixture::first_json(&created.stdout);
    let id = created["id"].as_str().unwrap();
    let output = fixture
        .command()
        .args([
            "start",
            "--in",
            id,
            "--replace",
            "--here",
            "--agent",
            "worker",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let path = Path::new(created["path"].as_str().unwrap());
    let agent_head = fs::read_to_string(fixture.root.path().join("agent-head")).unwrap();
    assert_eq!(git(path, &["rev-parse", "HEAD"]), agent_head);
    assert_ne!(agent_head.trim(), created["at"]["commit"]);
    let preview = fixture.ok(&["cleanup", "--dry-run"]);
    assert_eq!(preview["removed"], serde_json::json!([]), "{preview}");
    let kept = &preview["kept"][0];
    assert_eq!(kept["reason"]["reason"], "unpushed", "{preview}");
}

#[test]
fn a_start_outside_a_space_makes_top_level_workspaces() {
    let fixture = Fixture::with_config(Some(WORKTREE_AT_START));
    fixture.add_github_origin();
    fixture.script_github(&github_issue(12, "Clarify retries", "Retry twice."));
    let repo = fixture.repo.to_str().unwrap();
    let url = "https://github.com/team/project/issues/12";
    let elsewhere = fixture.root.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();

    let at_path = [repo, "--branch", "scratch", "--path", "../placed"];
    let on_branch = fixture.started_from(fixture.command().current_dir(&elsewhere), &at_path);
    let on_issue = fixture.started(&[url, "--repo", repo]);
    let at_commit = fixture.started_from(
        fixture.command().current_dir(&elsewhere),
        &[repo, "--mode", "audit", "--name", "Read only"],
    );

    for created in [&on_branch, &on_issue, &at_commit] {
        assert_eq!(
            created["parent"],
            serde_json::json!(SpaceRef::root()),
            "{created}"
        );
    }
    assert_eq!(on_branch["branch"], "scratch");
    // The daemon records the path as the file system resolves it, such as
    // macOS's /tmp in /private/tmp.
    let placed = fs::canonicalize(fixture.root.path())
        .unwrap()
        .join("placed");
    assert_eq!(on_branch["path"], placed.to_str().unwrap());
    assert_eq!(on_issue["name"], "Clarify retries");
    assert_eq!(on_issue["links"]["issues"][0]["url"], url);
    let named = fixture.space(at_commit["id"].as_str().unwrap());
    assert_eq!(named["name"], "Read only", "{named}");
    assert_eq!(at_commit["repository_id"], on_branch["repository_id"]);
}

#[test]
fn a_start_with_dot_as_parent_makes_a_child_and_reopens_it() {
    let fixture = Fixture::new();
    let parent = fixture.add("parent");
    let path = PathBuf::from(parent["path"].as_str().unwrap());
    let create = |args: &[&str]| {
        let mut command = fixture.command();
        command.current_dir(&path);
        fixture.started_from(&mut command, args)
    };

    let child = create(&["--branch", "child", "--parent", "."]);
    // A named parent keeps a creation out of an existing branch's
    // workspace, so the branch reopens without one.
    let again = create(&["r.", "--branch", "child", "--replace"]);

    assert_eq!(child["parent"]["id"], parent["id"], "{child}");
    assert_eq!(again["id"], child["id"], "{again}");
}

#[test]
fn a_start_takes_a_numeric_repository_beside_a_branch() {
    let fixture = Fixture::new();
    let created = fixture.started(&["1", "--branch", "fix"]);

    assert_eq!(created["branch"], "fix");
}

#[test]
fn a_start_refuses_an_unknown_repository_before_its_copy_picker() {
    let fixture = Fixture::new();
    let args = support::fixture::stub_start(&["--repo", "missing", "--copy"]);
    fixture.assert_refused_before_prompting(&args, "missing");
}

#[test]
fn a_start_offers_to_register_an_unregistered_checkout() {
    let fixture = Fixture::new();
    let other = repository_with(fixture.root.path(), "other", &[("tracked", "other\n")]);

    let (output, transcript) = fixture.interactive(
        &support::fixture::stub_start(&[
            other.to_str().unwrap(),
            "--branch",
            "fix",
            "--mode",
            "worker",
        ]),
        "y\n",
    );

    assert!(output.status.success(), "{} {transcript}", printed(&output));
    let listed = fixture.ok(&["list"]);
    let created = &listed.as_array().unwrap()[0];
    assert_eq!(created["branch"], "fix", "{listed}");
}

#[test]
fn a_base_names_the_space_the_user_is_in_with_s_dot() {
    let fixture = Fixture::new();
    let lower = fixture.add("lower");
    fixture.add("upper");
    let path = PathBuf::from(lower["path"].as_str().unwrap());
    let run = |args: &[&str]| {
        let mut command = fixture.command();
        command.current_dir(&path);
        fixture.ok_from(&mut command, args)
    };
    let at = fixture.started_from(
        fixture.command().current_dir(&path),
        &["--mode", "audit", "--base", "s.", "--parent", "0"],
    );
    let head = git(&path, &["rev-parse", "HEAD"]);
    assert_eq!(at["at"]["commit"], head.trim(), "{at}");
    run(&[
        "branch",
        "base",
        "set",
        "--workspace",
        &fixture.id("upper"),
        "s.",
    ]);
    let upper = fixture.space(&fixture.id("upper"));
    assert_eq!(upper["base_worktree"]["writers"][0]["name"], "lower");
    // Outside every workspace, `s.` is refused before a picker would ask
    // for the workspace or repository.
    for args in [
        &["branch", "base", "set", "s."][..],
        &support::fixture::stub_start(&["--mode", "audit", "--base", "s."]),
    ] {
        let output = (fixture.command().current_dir(fixture.root.path()))
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("`s.` names nothing here"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn hang_report_names_the_setup_a_create_waits_for() {
    let fixture = Fixture::new();
    let started = fixture.root.path().join("setup-started");
    install_test_script(
        fixture.repo.join("stuck-setup.sh"),
        format!(
            "#!/bin/sh\ntouch '{}'\npython3 -c 'import time; time.sleep(600)'\n",
            started.display()
        ),
    );
    commit_resource_config(&fixture.repo, "setup.command = 'stuck-setup.sh'\n");
    let repo = fixture.repo.to_str().unwrap();
    let mut create = fixture
        .command()
        .args(
            [
                &["--json"][..],
                &support::fixture::stub_start(&[repo, "--branch", "stuck"]),
            ]
            .concat(),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("setup started", || started.exists());
    let report = fixture.hang_report();
    let _ = create.kill();
    let _ = create.wait();
    assert!(report.contains("stuck-setup.sh"), "{report}");
}
