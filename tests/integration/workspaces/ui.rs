use super::approvals::pending_approval;
use super::forge::{forgejo_pull, script_api};
use super::resources::RESOURCE_CONFIG;
use super::zmx::{agent_in_session, zmx_calls};
use super::*;

#[test]
fn setup_completion_exempts_only_the_callers_own_execution() {
    let fixture = Fixture::new();
    fixture.add("first");
    let shoal = support::shoal_binary();
    let first_id = fixture.id("first");
    let complete = |depth: usize| {
        let mut words = vec![];
        for _ in 0..depth {
            words.extend([shoal, "run", "--workspace", &first_id, "--"]);
        }
        words.extend(["env", "SHOAL_COMPLETE=zsh", "_CLAP_COMPLETE_INDEX=2"]);
        words.extend([shoal, "--", "shoal", "setup", ""]);
        let output = fixture.command().args(&words[1..]).output().unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        String::from_utf8(output.stdout).unwrap()
    };
    let own = complete(1);
    assert!(own.lines().any(|line| line == "s1:first"), "{own}");
    let nested = complete(2);
    assert!(
        nested
            .lines()
            .any(|line| line.starts_with("s1:first:") && line.contains("runs work")),
        "{nested}"
    );
}

#[test]
fn restore_completes_a_workspaces_checkpoints_with_their_names() {
    let fixture = Fixture::new();
    fixture.add("first");
    fixture.ok(&[
        "checkpoint",
        &fixture.id("first"),
        "--name",
        "before the rebase",
    ]);
    let output = fixture
        .command()
        .args(["--", "shoal", "restore", "1", "--checkpoint", ""])
        .env("SHOAL_COMPLETE", "zsh")
        .env("_CLAP_COMPLETE_INDEX", "4")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let choices = String::from_utf8(output.stdout).unwrap();
    assert!(
        choices.lines().any(|line| line == "1:before the rebase"),
        "{choices}"
    );
}

#[test]
fn live_completion_uses_targets_state_override_workspace_context_and_scope() {
    let mut fixture = Fixture::with_config(Some(RESOURCE_CONFIG));
    fixture.ok(&["repo", "rename", fixture.repo.to_str().unwrap(), "project"]);
    let first = fixture.add("first");
    fixture.add("second");
    fixture.ok(&["acquire", "port", "web", "--space", &fixture.id("first")]);
    fixture.ok(&[
        "acquire",
        "resource",
        "devices",
        "--space",
        &fixture.id("first"),
        "--name",
        "tests",
    ]);
    let complete = |fixture: &Fixture, args: &[&str], cwd: &Path| {
        let state = fixture.root.path().join("state");
        let mut words = vec!["shoal", "--state-dir", state.to_str().unwrap()];
        words.extend_from_slice(args);
        let output = fixture
            .command()
            .arg("--")
            .args(&words)
            .env("SHOAL_COMPLETE", "bash")
            .env("_CLAP_COMPLETE_INDEX", (words.len() - 1).to_string())
            .env("SHOAL_STATE_DIR", fixture.root.path().join("wrong-state"))
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    for args in [
        vec!["repo", "rm", "pr"],
        vec!["start", "--wait", "103", "--repo", "pr"],
    ] {
        assert!(
            complete(&fixture, &args, fixture.root.path()).contains(&"project".into()),
            "{args:?}"
        );
    }
    let completions = complete(&fixture, &["status", ""], fixture.root.path());
    assert!(completions.contains(&"s1".into()), "{completions:?}");
    let choices = complete(&fixture, &["rm", "--wait", "1", ""], fixture.root.path());
    assert!(choices.contains(&"s2".into()), "{choices:?}");
    assert!(!choices.contains(&"s1".into()), "{choices:?}");
    for words in [
        vec!["run", "--workspace", ""],
        vec!["link", "pr42", "assigned", "--space", ""],
    ] {
        let completions = complete(&fixture, &words, fixture.root.path());
        assert!(completions.contains(&"s1".into()), "{completions:?}");
    }
    let choices = complete(&fixture, &["repo", "rm", ""], fixture.root.path());
    let target = choices.iter().position(|v| v == "project").unwrap();
    assert!(
        choices
            .iter()
            .enumerate()
            .filter(|(_, v)| v.starts_with('-'))
            .all(|(i, _)| i > target)
    );
    let choices = complete(&fixture, &["resume", ""], fixture.root.path());
    assert_eq!(choices[0], "--all", "{choices:?}");
    assert!(choices.contains(&"s1".into()), "{choices:?}");
    assert_eq!(choices.iter().filter(|v| *v == "--all").count(), 1);
    fixture.save_stopped_command(&first);
    let resumable = || {
        let output = fixture
            .command()
            .args(["--", "shoal", "resume", ""])
            .env("SHOAL_COMPLETE", "zsh")
            .env("_CLAP_COMPLETE_INDEX", "2")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        String::from_utf8(output.stdout).unwrap()
    };
    let choices = resumable();
    assert!(
        choices.contains("s1:first: stopped: 1 command"),
        "{choices}"
    );
    let described = |args: &[&str]| {
        let mut words = vec!["shoal"];
        words.extend_from_slice(args);
        let output = fixture
            .command()
            .arg("--")
            .args(&words)
            .env("SHOAL_COMPLETE", "zsh")
            .env("_CLAP_COMPLETE_INDEX", (words.len() - 1).to_string())
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    for args in [
        vec!["stop", ""],
        vec!["done", "--undo", ""],
        vec!["ready", "--undo", "--space", ""],
        vec!["release", "hold", "--space", ""],
        vec!["branch", "base", "clear", "--workspace", ""],
    ] {
        let choices = described(&args);
        assert!(
            !choices.iter().any(|choice| choice.starts_with("2:")),
            "{args:?} {choices:?}"
        );
    }
    fixture.ok(&[
        "acquire",
        "hold",
        "--space",
        &fixture.id("second"),
        "--name",
        "review",
    ]);
    let completions = described(&["release", "hold", "--space", ""]);
    assert!(completions.contains(&"s2:second".into()), "{completions:?}");
    let failed = fixture
        .command()
        .args([
            "create",
            fixture.repo.to_str().unwrap(),
            "--branch",
            "broken",
            "--base",
            "not-a-ref",
        ])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    let choices = described(&["run", "--workspace", ""]);
    assert!(
        choices
            .iter()
            .any(|choice| choice.starts_with("s3:broken:") && choice.contains("is failed")),
        "{choices:?}"
    );
    assert!(choices.contains(&"s2:second".into()), "{choices:?}");
    fixture.ok(&[
        "release",
        "hold",
        "--space",
        &fixture.id("second"),
        "--name",
        "review",
    ]);
    let completions = described(&["run", "--workspace", ""]);
    assert!(completions.contains(&"s2:second".into()), "{completions:?}");
    let completions = complete(&fixture, &["stop", "--all", ""], fixture.root.path());
    assert!(!completions.contains(&"--all".into()), "{completions:?}");
    let cwd = Path::new(first["path"].as_str().unwrap());
    fs::write(cwd.join(".shoal.toml"), "[commands]\nreview = ['tuicr']\n").unwrap();
    let names = fixture
        .command()
        .env("SHOAL_STATE_DIR", fixture.root.path().join("state"))
        .args([
            "--",
            "shoal",
            "run",
            "rev",
            "--workspace",
            &fixture.id("unknown"),
        ])
        .env("SHOAL_COMPLETE", "bash")
        .env("_CLAP_COMPLETE_INDEX", "2")
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(names.status.success(), "{}", printed(&names));
    assert!(
        String::from_utf8_lossy(&names.stdout)
            .lines()
            .any(|line| line == "review")
    );
    let completions = complete(&fixture, &["rev"], cwd);
    assert!(completions.contains(&"review".into()), "{completions:?}");
    let completions = complete(&fixture, &["review", "ls", ""], cwd);
    assert!(completions.contains(&"s1".into()), "{completions:?}");
    let completions = complete(&fixture, &["acquire", "port", "w"], cwd);
    assert!(completions.contains(&"web".into()), "{completions:?}");
    let completions = complete(&fixture, &["release", "port", "w"], cwd);
    assert!(completions.contains(&"web".into()), "{completions:?}");
    let completions = complete(&fixture, &["acquire", "resource", "d"], cwd);
    assert!(completions.contains(&"devices".into()), "{completions:?}");
    let completions = complete(
        &fixture,
        &[
            "acquire",
            "resource",
            "devices",
            "--space",
            &fixture.id("first"),
            "--member",
            "b",
        ],
        fixture.root.path(),
    );
    assert!(completions.contains(&"beta".into()), "{completions:?}");
    let completions = complete(
        &fixture,
        &[
            "release",
            "resource",
            "devices",
            "--space",
            &fixture.id("first"),
            "--name",
            "t",
        ],
        fixture.root.path(),
    );
    assert!(completions.contains(&"tests".into()), "{completions:?}");
    let completions = complete(
        &fixture,
        &[
            "acquire",
            "resource",
            "devices",
            "--space",
            "0b9c3a52-6f4e-4d8a-9c1e-2f7b5d3a1e09",
            "--member",
            "b",
        ],
        cwd,
    );
    assert!(!completions.contains(&"beta".into()), "{completions:?}");
    fixture.ok(&["rm", "--wait", &fixture.id("second")]);
    let completions = complete(&fixture, &["rm", "--wait", ""], cwd);
    assert!(!completions.contains(&"second".into()), "{completions:?}");
    fixture.add("second");
    let scoped = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("first"),
        "--",
        "env",
        "SHOAL_COMPLETE=bash",
        "_CLAP_COMPLETE_INDEX=2",
        support::shoal_binary(),
        "--",
        "shoal",
        "rm",
        "",
    ]);
    assert!(
        scoped.status.success(),
        "{}",
        String::from_utf8_lossy(&scoped.stderr)
    );
    let text = String::from_utf8(scoped.stdout).unwrap();
    assert!(text.lines().any(|line| line == "s1"), "{text}");
    assert!(!text.lines().any(|line| line == "s2"), "{text}");
    assert!(!fixture.root.path().join("wrong-state").exists());
}

#[test]
fn space_defaults_and_explicit_dot_keep_their_meaning_after_cd() {
    let fixture = Fixture::new();
    let own = fixture.add("context-own");
    let other = fixture.add("context-other");
    let own_path = Path::new(own["path"].as_str().unwrap());
    let other_path = Path::new(other["path"].as_str().unwrap());
    for (path, name) in [(own_path, "own-only"), (other_path, "other-only")] {
        fs::write(
            path.join(".shoal.toml"),
            format!("[commands]\n{name} = ['true']\n"),
        )
        .unwrap();
    }
    let nested = own_path.join("nested/deep");
    fs::create_dir_all(&nested).unwrap();
    let alias = fixture.root.path().join("alias");
    std::os::unix::fs::symlink(&nested, &alias).unwrap();

    let command = |cwd: &Path, scoped: bool, completion: bool| {
        if scoped {
            let mut command = fixture.command();
            command
                .args([
                    "run",
                    "--workspace",
                    &fixture.id("context-own"),
                    "--",
                    "sh",
                    "-c",
                    "cd \"$1\"; shift; exec \"$@\"",
                    "context-test",
                ])
                .arg(cwd)
                .arg("env");
            // Completion variables belong to the inner process, after scope delivery.
            if completion {
                command.args(["SHOAL_COMPLETE=bash", "_CLAP_COMPLETE_INDEX=2"]);
            }
            command.arg(support::shoal_binary());
            command
        } else {
            let mut command = fixture.command();
            command.current_dir(cwd);
            if completion {
                command
                    .env("SHOAL_COMPLETE", "bash")
                    .env("_CLAP_COMPLETE_INDEX", "2")
                    .env("SHOAL_STATE_DIR", fixture.root.path().join("state"));
            }
            command
        }
    };
    for (cwd, scoped) in [
        (nested.as_path(), false),
        (alias.as_path(), false),
        (fixture.root.path(), true),
        (other_path, true),
    ] {
        let here: &[&str] = if scoped { &[] } else { &["."] };
        for args in [
            [&["--json", "run"][..], &["-w", "."]].concat(),
            [&["--json", "config", "show"][..], here].concat(),
        ] {
            let output = command(cwd, scoped, false).args(&args).output().unwrap();
            assert!(output.status.success(), "{args:?}: {}", printed(&output));
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(text.contains("own-only"), "{text}");
            assert!(!text.contains("other-only"), "{text}");
        }
        let output = command(cwd, scoped, false)
            .args([&["--json", "status"][..], here].concat())
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        let selector = format!("s{}", own["number"]);
        assert_eq!(
            result["lines"][0]["selector"],
            selector.as_str(),
            "{result}"
        );

        let output = command(cwd, scoped, true)
            .args(["--", "shoal", "run", "own"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        assert!(
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line == "own-only")
        );
    }
    for args in [
        vec!["stop"],
        vec!["config", "show", &fixture.id("context-other")],
    ] {
        let output = command(other_path, true, false)
            .args(&args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}");
    }
    let outside = |args: &[&str]| {
        command(fixture.root.path(), true, false)
            .args(args)
            .output()
            .unwrap()
    };
    let listing = outside(&["--json", "run"]);
    assert!(listing.status.success(), "{}", printed(&listing));
    assert!(
        !String::from_utf8_lossy(&listing.stdout).contains("own-only"),
        "{}",
        printed(&listing)
    );
    let refused = outside(&["run", "--", "pwd"]);
    assert!(
        !refused.status.success()
            && String::from_utf8_lossy(&refused.stderr).contains("--workspace"),
        "{}",
        printed(&refused)
    );
    let output = command(&nested, false, false).arg("cd").output().unwrap();
    assert!(!output.status.success());
    let output = command(&nested, false, false)
        .args(["--json", "run"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("own-only"),
        "{}",
        printed(&output)
    );
    // The worktree's repository still gives the config a context, though
    // not the workspace's own settings.
    let output = command(&nested, false, false)
        .args(["--json", "config", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("own-only"),
        "{}",
        printed(&output)
    );
    let output = command(&nested, false, false)
        .args(["--json", "status"])
        .output()
        .unwrap();
    let status: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(status.get("workspace").is_none(), "{status}");
}

#[test]
fn status_summarizes_current_workspace_work_and_supports_json() {
    let config = format!("{RESOURCE_CONFIG}\n[cleanup.pr]\nenabled=false\n");
    let mut fixture = Fixture::with_config(Some(&config));
    let workspace = fixture.add("summary");
    let watch = serde_json::json!({
        "urls": ["https://forge.example/team/repo/pulls/7"],
        "head": null,
        "error": null
    });
    fixture.put_registration(workspace["id"].as_str().unwrap(), watch);
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(path.join("tracked"), "changed\nagain\n").unwrap();
    fs::write(path.join("added"), "new\n").unwrap();
    git(path, &["add", "added"]);
    fixture.ok(&["acquire", "port", "web", "--space", &fixture.id("summary")]);
    fixture.ok(&[
        "acquire",
        "resource",
        "devices",
        "--space",
        &fixture.id("summary"),
        "--name",
        "tests",
    ]);
    fixture.ok(&[
        "acquire",
        "resource",
        "signing",
        "--space",
        &fixture.id("summary"),
    ]);
    fixture.add("waiter");
    assert_eq!(
        fixture
            .run(&[
                "acquire",
                "resource",
                "signing",
                "--space",
                &fixture.id("waiter")
            ])
            .status
            .code(),
        Some(2)
    );

    let started = fixture.root.path().join("status-started");
    let finish = fixture.root.path().join("status-finish");
    let mut execution = fixture
        .command()
        .args([
            "run",
            "--workspace",
            &fixture.id("summary"),
            "--",
            "sh",
            "-c",
            "touch \"$1\"; while test ! -f \"$2\"; do sleep 0.02; done",
            "status-test",
            started.to_str().unwrap(),
            finish.to_str().unwrap(),
        ])
        .spawn()
        .unwrap();
    wait_until("execution to start", || started.exists());

    let output = fixture
        .command()
        .args(["--json", "status", "."])
        .current_dir(path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        status["lines"].as_array().map(Vec::len),
        Some(1),
        "{status}"
    );
    let line = &status["lines"][0]["line"];
    assert_eq!(line["kind"], "space", "{status}");
    assert_eq!(line["name"], "summary", "{status}");

    let id = fixture.id("summary");
    let overview = fixture.overview(&id);
    let worktree = &overview["fields"]["worktree"];
    assert_eq!(worktree["branch"], "summary", "{overview}");
    assert_eq!(worktree["setup"]["state"], "finished", "{overview}");
    assert_eq!(fixture.section(&id, "diff")["total"], 2);
    let usage = fixture.section(&id, "usage");
    assert_eq!(usage["executions"].as_array().unwrap().len(), 1);
    let leases = fixture.section(&id, "lease");
    assert_eq!(leases["ports"].as_array().unwrap().len(), 1);
    assert_eq!(leases["resources"].as_array().unwrap().len(), 2);
    assert_eq!(leases["simulators"], serde_json::json!([]));
    assert_eq!(
        fixture.section(&id, "cleanup")["pr_watch"]["urls"][0],
        "https://forge.example/team/repo/pulls/7"
    );
    let unread = |space: &str| {
        let overview = fixture.overview(&fixture.id(space));
        let relations = overview["relations"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        (relations.iter())
            .find(|relation| relation["step"] == "alert")
            .map_or(Value::Null, |alerts| alerts["noted"].clone())
    };
    assert_eq!(unread("summary"), Value::Null);
    assert_eq!(unread("waiter"), 1);

    git(
        &fixture.repo,
        &["remote", "add", "origin", "https://forge.example/team/repo"],
    );
    let home = fixture.root.path();
    let sha = "7".repeat(40);
    let mut pull = forgejo_pull(7, "open", "summary", &sha);
    pull["mergeable"] = false.into();
    script_api(home, "repos/team/repo/pulls/7", &pull);
    script_api(
        home,
        &format!("repos/team/repo/commits/{sha}/status?limit=50"),
        &serde_json::json!({"total_count": 2, "statuses": [
            {"context": "ci / rust", "status": "success"}, {"context": "review", "status": "pending"}
        ]}),
    );
    fixture.ok(&["link", "pr7", "assigned", "--space", &id]);
    let status = fixture.ok(&["status", &id]);
    let pr = &status["lines"][0]["line"]["prs"][0];
    let selector = pr["selector"].as_str().unwrap_or_default();
    assert!(selector.ends_with("pr7"), "{status}");
    assert_eq!(pr["state"]["state"], "open", "{status}");
    assert_eq!(pr["state"]["conflicts"], true, "{status}");
    assert_eq!(pr["state"]["checks"]["state"], "pending", "{status}");
    assert_eq!(
        fixture.section(&id, "cleanup")["reason"]["reason"],
        "pr_watch"
    );

    let text = fixture.run(&["status", &id]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(
        text.contains("summary") && text.contains("pr7 open, checks pending, conflicts"),
        "{text}"
    );

    for target in [
        vec!["https://forge.example/team/repo/pulls/7/"],
        vec!["resource", "devices"],
        vec!["resource", "signing"],
    ] {
        let found = fixture.ok(&[&["status"], target.as_slice()].concat());
        let found = found.as_array().unwrap();
        assert_eq!(found.len(), 1, "{target:?}");
        assert_eq!(found[0]["id"], fixture.id("summary").as_str(), "{target:?}");
    }
    for target in [
        vec!["pr7"],
        vec!["pr8"],
        vec!["i7"],
        vec!["pr", "7"],
        vec!["7"],
        vec!["https://forge.example/team/other/pulls/7"],
        vec!["resource", "missing"],
        vec!["pr"],
        vec!["ci2765"],
        vec!["summary", "7"],
    ] {
        let output = fixture.run(&[&["status"], target.as_slice()].concat());
        assert!(!output.status.success(), "{target:?}");
    }
    let scoped = |workspace: &str| {
        fixture
            .command()
            .args([
                "run",
                "--workspace",
                &fixture.id(workspace),
                "--",
                support::shoal_binary(),
            ])
            .args(["--json", "status", "resource", "devices"])
            .output()
            .unwrap()
    };
    let own = scoped("summary");
    assert!(own.status.success());
    let own: Value = serde_json::from_slice(&own.stdout).unwrap();
    assert_eq!(own[0]["name"], "summary");
    let other = scoped("waiter");
    assert!(other.status.success(), "{}", printed(&other));
    let other: Value = serde_json::from_slice(&other.stdout).unwrap();
    assert_eq!(other[0]["name"], "summary");

    let current_pr = fixture
        .command()
        .args(["--json", "status", "pr."])
        .current_dir(path)
        .output()
        .unwrap();
    assert!(current_pr.status.success(), "{}", printed(&current_pr));
    let current_pr: Value = serde_json::from_slice(&current_pr.stdout).unwrap();
    assert_eq!(current_pr["lines"][0]["line"]["kind"], "pr", "{current_pr}");

    fs::write(finish, "done").unwrap();
    assert!(execution.wait().unwrap().success());
}

#[test]
fn view_shows_a_space_s_overview_and_one_of_its_sections() {
    let fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    fixture.add("overview");
    let id = fixture.id("overview");
    fixture.ok(&["acquire", "port", "web", "--space", &id]);
    let number = fixture.space(&id)["number"].clone();
    let space = format!("s{number}");

    let overview = fixture.ok(&["view", &space]);
    assert_eq!(overview["line"]["line"]["kind"], "space", "{overview}");
    let sections: Vec<&str> = (overview["sections"].as_array().unwrap().iter())
        .filter_map(|section| section["section"].as_str())
        .collect();
    assert!(sections.contains(&"lease"), "{overview}");

    let lease = fixture.ok(&["view", &format!("{space}/lease")]);
    assert_eq!(lease["section"], "lease", "{lease}");
    assert_eq!(lease["ports"][0]["name"], "web", "{lease}");
    let refused = fixture.run(&["view", &format!("{space}/commit")]);
    assert!(!refused.status.success(), "{}", printed(&refused));

    git(
        &fixture.repo,
        &["remote", "add", "origin", "https://forge.example/team/repo"],
    );
    let path = fixture.space(&id)["path"].clone();
    let worktree = std::path::Path::new(path.as_str().unwrap());
    let parent = fixture.repo.parent().unwrap();
    let name = fixture.repo.file_name().unwrap().to_str().unwrap();
    for (directory, repo) in [
        (worktree, None),
        (worktree, Some("r.")),
        (parent, Some(name)),
    ] {
        let mut command = fixture.command();
        command.args(["--json", "view", "pr7/commit"]);
        command.args(repo.map(|repo| ["--repo", repo]).into_iter().flatten());
        let pr = command.current_dir(directory).output().unwrap();
        // The test forge has no fixture for the commits, so the read
        // reaching the repository's PR shows the repository resolved.
        let stderr = String::from_utf8_lossy(&pr.stderr);
        assert!(
            stderr.contains("repos/team/repo/pulls/7/commits"),
            "{repo:?}: {}",
            printed(&pr)
        );
    }
}

#[test]
fn status_keeps_shared_state_when_the_worktree_is_missing() {
    let fixture = Fixture::with_config(Some("[cleanup.auto]\nenabled=false\n"));
    let workspace = fixture.add("missing-status");
    fixture.ok(&[
        "acquire",
        "port",
        "web",
        "--space",
        &fixture.id("missing-status"),
    ]);
    fs::remove_dir_all(workspace["path"].as_str().unwrap()).unwrap();

    let id = fixture.id("missing-status");
    let space = fixture.space(&id);
    assert_eq!(space["name"], "missing-status");
    let leases = fixture.section(&id, "lease");
    assert_eq!(leases["ports"].as_array().unwrap().len(), 1);
    let diff = fixture.run(&["view", &format!("s{}/diff", space["number"])]);
    assert!(!diff.status.success(), "{}", printed(&diff));
}

#[test]
fn workspace_targets_and_dot_precede_the_picker_and_the_directory_selects_none() {
    let fixture = Fixture::new();
    let own = fixture.add("selection-own");
    let other = fixture.add("selection-other");
    let nested = Path::new(own["path"].as_str().unwrap()).join("nested");
    fs::create_dir(&nested).unwrap();
    let bin = fixture.root.path().join("bin");
    let picked = fixture.root.path().join("picked");
    let fzf = bin.join("fzf");
    install_test_script(
        &fzf,
        "#!/bin/sh\ntouch \"$HOME/picked\"\nawk -F '\\t' -v id=\"$PICK_ID\" '$1 == id {print}'\n",
    );

    for action in [&["status"][..], &["stop"]] {
        let pick = other["id"].as_str().unwrap();
        for (cwd, explicit, json, expected, picker) in [
            (nested.as_path(), Some("."), false, &own, false),
            (nested.as_path(), Some("."), true, &own, false),
            (nested.as_path(), other["id"].as_str(), false, &other, false),
            (nested.as_path(), other["id"].as_str(), true, &other, false),
            (nested.as_path(), None, false, &other, true),
            (fixture.root.path(), None, false, &other, true),
        ] {
            let (_master, slave) = pty::open();
            let mut command = fixture.command();
            command
                .current_dir(cwd)
                .env("PICK_ID", pick)
                .stdin(slave.try_clone().unwrap())
                .stderr(slave);
            if json {
                command.arg("--json");
            }
            command.args(action).args(explicit);
            let output = command.output().unwrap();
            if picker && action == ["stop"] {
                assert!(!output.status.success(), "{}", printed(&output));
                assert!(!picked.exists());
                continue;
            }
            if picker && action == ["status"] {
                assert!(output.status.success(), "{}", printed(&output));
                assert!(!picked.exists());
                continue;
            }
            assert!(output.status.success(), "{action:?}: {}", printed(&output));
            assert_eq!(picked.exists(), picker);
            if picker {
                fs::remove_file(&picked).unwrap();
            }
            let selector = format!("s{}", expected["number"]);
            if action == ["status"] && json {
                let result: Value = serde_json::from_slice(&output.stdout).unwrap();
                assert_eq!(
                    result["lines"][0]["selector"],
                    selector.as_str(),
                    "{result}"
                );
            } else if action == ["status"] {
                let text = String::from_utf8_lossy(&output.stdout);
                let name = expected["name"].as_str().unwrap();
                assert!(text.starts_with(&selector) && text.contains(name), "{text}");
            }
        }
        for (cwd, args) in [
            (nested.as_path(), [action, &["missing"]].concat()),
            (fixture.root.path(), [action, &["missing"]].concat()),
            (fixture.root.path(), [&["--json"], action].concat()),
        ] {
            if args == ["--json", "status"] {
                continue;
            }
            let (_master, slave) = pty::open();
            let output = fixture
                .command()
                .current_dir(cwd)
                .env("PICK_ID", other["id"].as_str().unwrap())
                .args(args)
                .stdin(slave.try_clone().unwrap())
                .stderr(slave)
                .output()
                .unwrap();
            assert!(!output.status.success(), "{}", printed(&output));
            assert!(!picked.exists());
        }
    }
}

#[test]
fn status_without_a_target_outside_a_space_shows_shoal() {
    let fixture = Fixture::new();
    fixture.add("elsewhere");
    let output = fixture
        .command()
        .args(["--json", "status"])
        .current_dir(fixture.root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let status: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(status["running"], true, "{status}");
    assert!(status["daemon"]["pid"].is_u64(), "{status}");
    assert!(status.get("workspace").is_none(), "{status}");
}

#[test]
fn log_shows_the_space_dot_names_else_shoal_s() {
    let fixture = Fixture::new();
    let here = PathBuf::from(fixture.add("here")["path"].as_str().unwrap());
    fixture.add("elsewhere");
    let log = |cwd: &Path, space: &[&str]| -> Vec<Value> {
        let output = fixture
            .command()
            .args(["--json", "log", "--limit", "1000"])
            .args(space)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        let stdout = String::from_utf8(output.stdout).unwrap();
        stdout
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    };
    let inside = log(&here, &["."]);
    assert!(!inside.is_empty());
    assert!(
        inside.iter().all(|entry| entry["name"] == "here"),
        "{inside:?}"
    );
    // Without `.`, the directory selects no space.
    for outside in [log(fixture.root.path(), &[]), log(&here, &[])] {
        let names: std::collections::BTreeSet<_> = outside
            .iter()
            .filter_map(|entry| entry["name"].as_str())
            .collect();
        assert_eq!(names, ["elsewhere", "here"].into(), "{outside:?}");
        assert!(
            outside
                .iter()
                .any(|entry| entry["type"] == "shoal" && entry["kind"] == "daemon_started"),
            "{outside:?}"
        );
    }
}

#[test]
fn set_without_arguments_picks_a_space_and_asks_for_its_name() {
    let fixture = Fixture::new();
    fixture.add("other");
    let id = fixture.add("topic")["id"].as_str().unwrap().to_owned();
    let (output, rows) = fixture.pick(&["set"], &id, "Login retries\n");
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.contains("other"), "{rows}");
    assert_eq!(fixture.space(&id)["name"], "Login retries");
    assert_eq!(fixture.space(&fixture.id("other"))["name"], "other");
}

#[test]
fn workspace_commands_select_from_a_deleted_current_directory() {
    use std::{ffi::CString, os::unix::process::CommandExt};

    let fixture = Fixture::new();
    let workspace = fixture.add("available");
    let bin = fixture.root.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let picked = fixture.root.path().join("picked");
    let fzf = bin.join("fzf");
    // Bash reports getcwd failures at startup if the picker inherits a deleted cwd.
    install_test_script(&fzf, "#!/bin/bash\npwd -P > \"$HOME/picked\"\ncat\n");
    fs::write(
        fixture.root.path().join("zmx-sessions"),
        "  name=available\tclients=0\n",
    )
    .unwrap();
    let mut agent = Some(agent_in_session(&fixture, "available", "available"));

    for args in [
        vec!["run"],
        vec!["run", "-w", workspace["id"].as_str().unwrap(), "--", "pwd"],
        vec!["run", "--", "pwd"],
        vec!["set", "--name", "Renamed"],
        vec!["attach"],
        vec!["rm", "--wait", "--yes"],
    ] {
        if args[0] == "rm" {
            drop(agent.take());
        }
        let deleted = fixture.root.path().join("deleted");
        fs::create_dir(&deleted).unwrap();
        let path = CString::new(deleted.as_os_str().as_encoded_bytes()).unwrap();
        let mut command = fixture.command();
        command.current_dir(&deleted).args(&args);
        // Delete only the child's cwd, after chdir and before exec; never change
        // the test process's directory or the fixture's managed worktree.
        // The path is a `CString` already, so the hook allocates nothing.
        // SAFETY: unlinkat is async-signal-safe.
        unsafe {
            command.pre_exec(move || {
                let directory = rustix::fs::AtFlags::REMOVEDIR;
                rustix::fs::unlinkat(rustix::fs::CWD, path.as_c_str(), directory)?;
                Ok(())
            });
        }
        let (output, transcript) = fixture.interactive_command(&mut command, "");
        assert!(
            output.status.success(),
            "{args:?} {transcript} {}",
            printed(&output)
        );
        assert!(output.stderr.is_empty(), "{}", printed(&output));
        let stdout = String::from_utf8(output.stdout).unwrap();
        if args[0] == "attach" {
            let attached = zmx_calls(&fixture)
                .into_iter()
                .rfind(|call| call[0] == "attach");
            assert_eq!(attached.unwrap(), ["attach", "available"]);
        } else {
            assert!(transcript.is_empty(), "{transcript}");
        }
        if args[0] == "run" {
            if args.len() > 1 {
                assert_eq!(stdout.trim(), workspace["path"].as_str().unwrap());
            }
            if args.get(1) != Some(&"--") {
                assert!(!picked.exists(), "{args:?}");
                continue;
            }
        } else if args[0] == "set" {
            assert!(stdout.contains("1 available to Renamed"), "{stdout}");
        } else if args[0] == "attach" {
            assert!(stdout.is_empty(), "{stdout}");
        } else {
            assert!(fixture.ok(&["list"]).as_array().unwrap().is_empty());
        }
        assert_eq!(fs::read_to_string(&picked).unwrap().trim(), "/");
        fs::remove_file(&picked).unwrap();
    }
}

#[test]
fn noninteractive_missing_targets_do_not_open_pickers() {
    let fixture = Fixture::with_config(Some("[commands]\ncheck = ['true']\n"));
    fixture.add("available");
    let picked = fixture.root.path().join("picked");
    install_test_script(
        fixture.root.path().join("bin/fzf"),
        "#!/bin/sh\ntouch \"$HOME/picked\"\nhead -n 1\n",
    );
    for args in [
        &["start"][..],
        &["run", "--", "true"],
        &["rm", "--wait"],
        &["checkpoint"],
        &["set"],
        &["stop"],
        &["diff"],
        &["view", "pr12"],
        &["done"],
        &["check"],
    ] {
        for json in [false, true] {
            let mut command = fixture.command();
            if json {
                command.arg("--json");
            }
            let output = command.args(args).output().unwrap();
            assert!(!output.status.success(), "{args:?}: {}", printed(&output));
            assert!(!picked.exists(), "{args:?}");
        }
    }
}

#[test]
fn bash_function_navigates_after_add_and_away_after_rm() {
    shell_function_navigates_after_add_and_away_after_rm("bash");
}

#[test]
fn zsh_function_navigates_after_add_and_away_after_rm() {
    shell_function_navigates_after_add_and_away_after_rm("zsh");
}

fn shell_function_navigates_after_add_and_away_after_rm(shell: &str) {
    let fixture = Fixture::new();
    let integration = fixture.root.path().join("integration.sh");
    fs::write(&integration, fixture.run(&["shell", "init"]).stdout).unwrap();
    let script = r#"
set -e
. "$INTEGRATION"
# The selector of the workspace this shell is in, which `.` names.
here() {
  shoal --json status . | python3 -c 'import json,sys; print(json.load(sys.stdin)["lines"][0]["selector"])'
}
cd "$REPO"
shoal create "$REPO" --branch navigate
test "${PWD##*/}" = navigate
navigate=$(here)
shoal_repo_dir="$(dirname "$PWD")"
# Made outside a space, it is a top-level workspace, not a child.
cd "$REPO"
shoal create "$REPO" --branch other
test "${PWD##*/}" = other
shoal cd "$navigate"
shoal cd -
test "${PWD##*/}" = other
shoal cd -
test "${PWD##*/}" = navigate
cd "$REPO"
shoal cd "$navigate"
test "${PWD##*/}" = navigate
if shoal run --workspace "$navigate" -- sh -c 'exit 7'; then
  exit 1
else
  test "$?" -eq 7
fi
printf 'keep me' > untracked
if shoal rm .; then
  exit 1
fi
test "${PWD##*/}" = navigate
test -f untracked
rm untracked
mkdir nested
cd nested
shoal rm --wait .
test "$PWD" = "$shoal_repo_dir"
shoal cd -
test "${PWD##*/}" = other
shoal rm --wait .
test "$PWD" = "$shoal_repo_dir"
if shoal cd -; then
  exit 1
fi
test "$PWD" = "$shoal_repo_dir"
shoal create "$REPO" --branch acknowledged
test "${PWD##*/}" = acknowledged
acknowledged=$(here)
printf 'retained' > untracked
shoal done .
test "${PWD##*/}" = acknowledged
shoal done --undo .
rm untracked
shoal done .
until ! shoal status "$acknowledged" >/dev/null 2>&1; do sleep 0.1; done
_shoal_recover_directory
test "$PWD" = "$shoal_repo_dir"
shoal create "$REPO" --branch held
held=$(here)
shoal acquire hold --space "$held" --name review
shoal done --cleanup .
test "${PWD##*/}" = held
shoal release hold --space "$held" --name review
until ! shoal status "$held" >/dev/null 2>&1; do sleep 0.1; done
_shoal_recover_directory
test "$PWD" = "$shoal_repo_dir"
shoal create "$REPO" --branch completed
completed=$(here)
printf 'keep me' > untracked
shoal done --cleanup .
test "${PWD##*/}" = completed
shoal done --undo .
rm untracked
shoal done --cleanup .
until ! shoal status "$completed" >/dev/null 2>&1; do sleep 0.1; done
_shoal_recover_directory
test "$PWD" = "$shoal_repo_dir"
printf 'navigation-ok\n'
"#;
    let output = support::isolated(fixture.root.path(), shell)
        .arg("-c")
        .arg(script)
        .env("INTEGRATION", &integration)
        .env("REPO", &fixture.repo)
        .env(
            "PATH",
            format!(
                "{}:{}",
                Path::new(support::shoal_binary())
                    .parent()
                    .unwrap()
                    .display(),
                support::runner_path().to_string_lossy()
            ),
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{shell}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).ends_with("navigation-ok\n"));
}

#[test]
fn interactive_navigation_reports_missing_shell_integration() {
    let fixture = Fixture::new();
    let workspace = fixture.add("existing");

    let (cd, cd_stderr) = fixture.interactive(&["cd", &fixture.id("existing")], "");
    assert!(cd.status.success());
    assert_eq!(
        String::from_utf8(cd.stdout).unwrap(),
        format!("{}\n", workspace["path"].as_str().unwrap())
    );
    assert!(cd_stderr.contains("shell integration"), "{cd_stderr}");

    let piped = fixture.run(&["cd", &fixture.id("existing")]);
    assert!(piped.status.success());
    assert!(piped.stderr.is_empty());
    assert_eq!(
        String::from_utf8(piped.stdout).unwrap(),
        format!("{}\n", workspace["path"].as_str().unwrap())
    );

    let json = fixture.ok(&["cd", &fixture.id("existing")]);
    assert_eq!(json["path"], workspace["path"]);
}

#[test]
fn cd_previous_returns_to_the_workspace_left_and_navigates_with_json() {
    let fixture = Fixture::new();
    let first = fixture.add("first");
    let second = fixture.add("second");
    let path = |workspace: &Value| {
        fs::canonicalize(workspace["path"].as_str().unwrap())
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    };
    let directive = fixture.root.path().join("cd-directive");
    fs::write(&directive, "").unwrap();
    let cd = |from: &Path, args: &[&str]| {
        fixture
            .command()
            .current_dir(from)
            .env("SHOAL_SHELL_DIRECTIVE", &directive)
            .args(args)
            .output()
            .unwrap()
    };
    let none = cd(&fixture.repo, &["cd", "-"]);
    assert!(!none.status.success());
    let first_path = path(&first);
    let second_path = path(&second);
    assert!(
        cd(
            Path::new(&first_path),
            &["--json", "cd", &fixture.id("second")]
        )
        .status
        .success()
    );
    for (from, to) in [(&second_path, &first_path), (&first_path, &second_path)] {
        fs::write(&directive, "").unwrap();
        let output = cd(Path::new(from), &["--json", "cd", "-"]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap()["path"],
            to.as_str()
        );
        assert_eq!(fs::read_to_string(&directive).unwrap(), format!("{to}\n"));
    }
    fs::write(&directive, "").unwrap();
    let scoped = fixture
        .command()
        .args(["run", "--workspace", &fixture.id("second"), "--"])
        .args([
            "sh",
            "-c",
            r#"unset SHOAL_SCOPE_TOKEN; SHOAL_SHELL_DIRECTIVE="$0" "$1" --text cd "$2""#,
        ])
        .arg(&directive)
        .args([support::shoal_binary(), &fixture.id("second")])
        .output()
        .unwrap();
    assert!(scoped.status.success(), "{}", printed(&scoped));
    assert_eq!(fs::read_to_string(&directive).unwrap(), "");
    fixture.ok(&["rm", "--wait", &fixture.id("first")]);
    let removed = cd(Path::new(&second_path), &["cd", "-"]);
    assert!(!removed.status.success());
    assert_eq!(fs::read_to_string(&directive).unwrap(), "");
}

#[test]
fn previous_workspace_is_remembered_per_command_and_not_for_scoped_callers() {
    let fixture = Fixture::new();
    fixture.add("first");
    fixture.add("second");
    fixture.ok(&["status", &fixture.id("first")]);
    assert!(
        fixture
            .run(&["diff", &fixture.id("second")])
            .status
            .success()
    );
    let previous = fixture.ok(&["status", "-"]);
    assert_eq!(previous["lines"][0]["line"]["name"], "first", "{previous}");
    let unsupported = fixture.run(&["setup", "-"]);
    assert!(!unsupported.status.success());
    let binary = support::shoal_binary();
    let scoped = fixture
        .command()
        .args([
            "run",
            "--workspace",
            &fixture.id("first"),
            "--",
            binary,
            "--json",
            "status",
            "-",
        ])
        .output()
        .unwrap();
    assert!(!scoped.status.success());
}

#[test]
fn previous_space_returns_to_a_chat_only_where_the_command_acts_on_chats() {
    let fixture = Fixture::new();
    fixture.add("first");
    let (mut agent, chat) = super::chats::start_test_chat(&fixture, "planning");
    fixture.ok(&["status", &fixture.id("first")]);
    fixture.ok(&["status", &fixture.id("planning")]);
    let previous = fixture.ok(&["status", "-"]);
    let number = &fixture.space(&chat)["number"];
    let selector = format!("s{number}");
    assert_eq!(
        previous["lines"][0]["selector"],
        selector.as_str(),
        "{previous}"
    );
    let diff = fixture.run(&["diff", &fixture.id("first")]);
    assert!(diff.status.success(), "{}", printed(&diff));
    let refused = fixture.run(&["diff", &fixture.id("planning")]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let previous = fixture.run(&["diff", "-"]);
    assert!(previous.status.success(), "{}", printed(&previous));
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn menu_bindings_preserve_enter_status_cancel_and_scope() {
    let fixture = Fixture::new();
    let workspace = fixture.add("menu-worker");
    let bin = fixture.root.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let picker = bin.join("fzf");
    for scoped in [false, true] {
        for key in ["", "ctrl-o", "ctrl-v", "ctrl-z", "cancel"] {
            install_test_script(
                &picker,
                format!(
                    r#"#!/bin/sh
printf '%s\n' "$@" > "$HOME/picker-args"
cat > "$HOME/picker-input"
[ '{key}' != cancel ] || exit 130
printf '%s\n' '{key}'
head -n 1 "$HOME/picker-input"
"#
                ),
            );
            let menu_worker_id = fixture.id("menu-worker");
            let args = if scoped {
                vec![
                    "run",
                    "--workspace",
                    &menu_worker_id,
                    "--",
                    support::shoal_binary(),
                ]
            } else if key == "ctrl-o" {
                vec!["list"]
            } else {
                vec![]
            };
            fs::remove_file(fixture.root.path().join("picker-input")).ok();
            let listing = args == ["list"];
            let (output, transcript) =
                fixture.terminal_command(fixture.command().args(&args), "", listing);
            assert!(
                fixture.root.path().join("picker-input").exists(),
                "picker did not run: {transcript}"
            );
            let args = fs::read_to_string(fixture.root.path().join("picker-args")).unwrap();
            let input = fs::read_to_string(fixture.root.path().join("picker-input")).unwrap();
            assert!(input.contains(workspace["id"].as_str().unwrap()), "{input}");
            assert_eq!(input.contains("Add workspace"), !scoped);
            let unbound = scoped.then_some("ctrl-t,ctrl-a,ctrl-s,ctrl-d");
            let binds: String = [
                "enter", "ctrl-t", "ctrl-f", "ctrl-v", "ctrl-a", "ctrl-e", "ctrl-o", "ctrl-s",
                "ctrl-d",
            ]
            .iter()
            .map(|key| format!("--bind\n{key}:print({key})+accept\n"))
            .collect();
            assert!(args.contains(&binds), "{args}");
            assert_eq!(args.contains("start:unbind("), unbound.is_some(), "{args}");
            if let Some(keys) = unbound {
                assert!(args.contains(&format!("start:unbind({keys})")), "{args}");
            }
            assert_eq!(args.contains("tab:transform("), !scoped, "{args}");
            match key {
                "cancel" => {
                    assert_eq!(output.status.code(), Some(130), "{transcript}");
                }
                "ctrl-z" | "ctrl-v" => {
                    assert!(!output.status.success(), "{transcript}");
                }
                _ => {
                    assert!(output.status.success(), "{transcript}");
                    let shown = String::from_utf8_lossy(&output.stdout) + transcript.as_str();
                    assert!(shown.contains("menu-worker"), "{shown}");
                }
            }
        }
    }
    fs::remove_file(fixture.root.path().join("picker-input")).ok();
    fixture.interactive(&["list"], "");
    assert!(!fixture.root.path().join("picker-input").exists());
    let (output, transcript) = fixture.interactive(&["list", "--print"], "");
    assert!(output.status.success(), "{transcript}");
    assert!(!fixture.root.path().join("picker-input").exists());
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("menu-worker"),
        "{}",
        printed(&output)
    );
}

#[test]
fn bare_shoal_opens_on_the_inbox_and_switches_views() {
    let fixture = Fixture::new();
    let asker = fixture.add("asker");
    fixture.add("quiet");
    // Records its arguments and rows, then chooses the first row whose ID
    // starts with $PICK, or cancels when it is empty. `=ID` chooses a row
    // that was not in its input, as one a Tab reload brought is.
    install_test_script(
        fixture.root.path().join("bin/fzf"),
        r#"#!/bin/sh
printf '%s\n' "$@" > "$HOME/picker-args"
cat > "$HOME/picker-input"
[ -n "$PICK" ] || exit 130
printf '\n'
case "$PICK" in
=*) printf '%s\tloaded\n' "${PICK#=}" ;;
*) awk -F '\t' -v pick="$PICK" 'index($1, pick) == 1 { print; exit }' "$HOME/picker-input" ;;
esac
"#,
    );
    let read = |name: &str| fs::read_to_string(fixture.root.path().join(name)).unwrap();
    let open = |pick: &str, answer: &str| {
        let (output, transcript) =
            fixture.terminal_command(fixture.command().env("PICK", pick), answer, true);
        (
            output,
            transcript,
            read("picker-args"),
            read("picker-input"),
        )
    };

    let (_, _, args, rows) = open("", "");
    assert!(args.contains("--prompt\nspaces> \n"), "{args}");
    assert!(rows.contains(asker["id"].as_str().unwrap()), "{rows}");
    fixture.terminal_command(fixture.command().arg("inbox").env("PICK", ""), "", true);
    let args = read("picker-args");
    assert!(args.contains("--prompt\ninbox> \n"), "{args}");
    assert_eq!(read("picker-input"), "");

    ask(
        &fixture,
        "asker",
        "Which database?",
        &["Postgres or SQLite?"],
    );
    let id = asker["id"].as_str().unwrap();
    let listed = fixture.run(&["internal", "menu-rows", "inbox"]);
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert!(listed.starts_with(&format!("thread:{id}:")), "{listed}");
    let next = |prompt: &str| {
        let output = fixture
            .command()
            .env("FZF_PROMPT", prompt)
            .args(["internal", "menu-next"])
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let to_spaces = next("inbox> ");
    assert!(
        to_spaces.contains("change-prompt(spaces> )")
            && !to_spaces.contains("unbind(")
            && to_spaces.ends_with("internal menu-rows spaces\n"),
        "{to_spaces}"
    );
    let to_notifications = next("spaces> ");
    assert!(
        to_notifications.starts_with("unbind(ctrl-t,ctrl-f,ctrl-v,ctrl-e,ctrl-s,ctrl-d)+")
            && to_notifications.ends_with("internal menu-rows alerts\n"),
        "{to_notifications}"
    );
    let to_inbox = next("alerts> ");
    assert!(
        to_inbox.starts_with("unbind(ctrl-e,ctrl-s,ctrl-d)+")
            && to_inbox.ends_with("internal menu-rows inbox\n"),
        "{to_inbox}"
    );
    let sent = scoped_command(&fixture, "asker", &["send", "build finished"]);
    assert!(sent.status.success(), "{}", printed(&sent));
    let shown = fixture.run(&["internal", "menu-rows", "alerts"]);
    let shown = String::from_utf8(shown.stdout).unwrap();
    assert!(
        shown.starts_with(&format!("alert:{}\t", fixture.id("asker")))
            && shown.contains("build finished"),
        "{shown}"
    );
    assert_eq!(
        fixture.ok(&["alert", "list", "--unread"]),
        serde_json::json!([])
    );
    let sent = scoped_command(&fixture, "asker", &["send", "agent only"]);
    assert!(sent.status.success(), "{}", printed(&sent));
    let cleared = fixture
        .command()
        .args(["run", "--workspace", &fixture.id("asker"), "--", "sh", "-c"])
        // A second command keeps the scoped shell as the listing's parent.
        .arg(r#"env -u SHOAL_SCOPE_TOKEN "$0" internal menu-rows alerts; exit $?"#)
        .arg(support::shoal_binary())
        .output()
        .unwrap();
    assert!(!cleared.status.success(), "{}", printed(&cleared));
    assert!(
        !String::from_utf8_lossy(&cleared.stdout).contains("agent only"),
        "{}",
        printed(&cleared)
    );
    let cleared = fixture
        .command()
        .args(["run", "--workspace", &fixture.id("asker"), "--", "sh", "-c"])
        .arg(r#"env -u SHOAL_SCOPE_TOKEN "$0" --json alert list --all; exit $?"#)
        .arg(support::shoal_binary())
        .output()
        .unwrap();
    assert!(!cleared.status.success(), "{}", printed(&cleared));
    assert!(
        !String::from_utf8_lossy(&cleared.stdout).contains("agent only"),
        "{}",
        printed(&cleared)
    );
    let asker_id = fixture.id("asker");
    let sent = fixture.ok(&["send", &asker_id, "from the user", "--wake"]);
    let id = sent["alerts"][0].to_string();
    for args in [
        format!(r#"env -u SHOAL_SCOPE_TOKEN "$0" alert withdraw {id} --space {asker_id}"#),
        format!(r#"env -u SHOAL_SCOPE_TOKEN "$0" send {asker_id} 'as the user'"#),
    ] {
        let cleared = fixture
            .command()
            .args(["run", "--workspace", &asker_id, "--", "sh", "-c"])
            .arg(format!("{args}; exit $?"))
            .arg(support::shoal_binary())
            .output()
            .unwrap();
        assert!(!cleared.status.success(), "{}", printed(&cleared));
        let refused = String::from_utf8_lossy(&cleared.stderr);
        assert!(refused.contains("only with their scope token"), "{refused}");
    }
    let to_asker = fixture.ok(&["alert", "list", "--space", &asker_id, "--keep-unread"]);
    let texts: Vec<_> = (to_asker.as_array().unwrap().iter())
        .map(|alert| alert["message"].as_str().unwrap_or_default())
        .collect();
    assert!(texts.contains(&"from the user"), "{to_asker}");
    assert!(!texts.contains(&"as the user"), "{to_asker}");
    assert_eq!(
        fixture
            .ok(&["alert", "list", "--unread"])
            .as_array()
            .unwrap()
            .len(),
        1,
        "the refused listing marked nothing read"
    );
    let cleared = fixture
        .command()
        .args(["run", "--workspace", &fixture.id("asker"), "--", "sh", "-c"])
        .arg(r#"env -u SHOAL_SCOPE_TOKEN "$0" inbox --print; exit $?"#)
        .arg(support::shoal_binary())
        .output()
        .unwrap();
    assert!(!cleared.status.success(), "{}", printed(&cleared));
    assert!(
        !String::from_utf8_lossy(&cleared.stdout).contains("Which database?"),
        "{}",
        printed(&cleared)
    );
    fs::remove_file(fixture.root.path().join("picker-input")).unwrap();
    let mut scoped = fixture.command();
    scoped.args([
        "run",
        "--workspace",
        &fixture.id("asker"),
        "--",
        support::shoal_binary(),
        "inbox",
    ]);
    let (output, transcript) = fixture.terminal_command(&mut scoped, "", true);
    assert!(output.status.success(), "{transcript}");
    assert!(!fixture.root.path().join("picker-input").exists());
    assert!(transcript.contains("Which database?"), "{transcript}");

    // The worktree it opens in narrows nothing: the directory never picks.
    let path = Path::new(asker["path"].as_str().unwrap());
    fixture.interactive_command(fixture.command().current_dir(path).env("PICK", ""), "");
    let args = read("picker-args");
    assert!(!args.contains("--query"), "{args}");

    let (output, transcript, args, rows) = open("thread:", "Postgres\n");
    assert!(!args.contains("--query"), "{args}");
    assert!(output.status.success(), "{transcript}");
    assert!(args.contains("--prompt\ninbox> \n"), "{args}");
    assert!(
        args.contains("--bind\nstart:unbind(ctrl-e,ctrl-s,ctrl-d)\n"),
        "{args}"
    );
    assert!(args.contains("internal menu-next"), "{args}");
    assert!(rows.contains("Which database?"), "{rows}");
    assert_eq!(fixture.ok(&["inbox"]), serde_json::json!([]));
    let (output, transcript, _, _) = open(&format!("=alert:{}", fixture.id("quiet")), "");
    assert!(output.status.success(), "{transcript}");
    assert!(transcript.contains("quiet"), "{transcript}");
}

#[test]
fn inbox_decides_approvals_as_they_were_listed() {
    let fixture = Fixture::new();
    set_repository_toml(&fixture, "[ports.web]\nrequires_approval=true\n");
    let agent = fixture.add("agent");
    let pending = pending_approval(scoped_command(
        &fixture,
        "agent",
        &["acquire", "port", "web", "--reason", "serve preview"],
    ));
    // Chooses the row $PICK names; the regular prompt reads the decision.
    install_test_script(
        fixture.root.path().join("bin/fzf"),
        r#"#!/bin/sh
cat > "$HOME/picker-input"
printf '\n'
case "$PICK" in
=*) printf '%s\tloaded\n' "${PICK#=}" ;;
*) awk -F '\t' -v pick="$PICK" 'index($1, pick) == 1 { print; exit }' "$HOME/picker-input" ;;
esac
"#,
    );
    let decide = |pick: &str| {
        let mut command = fixture.command();
        command.arg("inbox").env("PICK", pick);
        fixture.terminal_command(&mut command, "y\n", true)
    };
    let id = pending["selector"].as_str().unwrap();
    let workspace = agent["id"].as_str().unwrap();
    let (output, transcript) = decide(&format!("=approval:{workspace}:{id}:1"));
    assert!(
        !output.status.success(),
        "{} {transcript}",
        printed(&output)
    );
    assert_eq!(fixture.ok(&["approvals"])[0]["status"], "pending");
    let (output, transcript) = decide("approval:");
    assert!(output.status.success(), "{transcript}");
    assert!(transcript.contains("serve preview"), "{transcript}");
    assert_eq!(fixture.ok(&["approvals"])[0]["status"], "approved");
}

#[test]
fn workspace_pickers_offer_all_workspaces_after_the_workspaces() {
    let fixture = Fixture::new();
    fixture.add("first");
    let (output, rows) = fixture.pick(&["leases", "hold"], "--all", "");
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.contains("first"), "{rows}");
    assert!(
        rows.lines()
            .last()
            .is_some_and(|row| row.starts_with("--all\t")),
        "{rows}"
    );
    let (output, rows) = fixture.pick(&["stop"], "", "");
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(rows.is_empty(), "{rows}");
}

#[test]
fn resume_picker_describes_what_each_space_would_resume() {
    let mut fixture = Fixture::new();
    let first = fixture.add("first");
    let second = fixture.add("second");
    let idle = fixture.add("idle");
    let gone = fixture.add("gone");
    let idle_path = Path::new(idle["path"].as_str().unwrap());
    let (output, rows) = fixture.pick(&["resume"], "--all", "");
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.is_empty(), "{rows}");
    fixture.ok(&["rm", "--wait", &fixture.id("gone"), "--yes"]);
    let gone = gone["id"].as_str().unwrap();
    fixture.save_stopped_command(&second);
    let (output, rows) = fixture.pick(&["resume"], second["id"].as_str().unwrap(), "");
    assert!(output.status.success(), "{}", printed(&output));
    let rows = rows.lines().collect::<Vec<_>>();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(
        rows[0].contains("second") && rows[0].contains("stopped: 1 command"),
        "{rows:?}"
    );
    let (_, rows) = fixture.pick(&["restore"], "", "");
    let rows = rows.lines().collect::<Vec<_>>();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].starts_with(&format!("{gone}\t")), "{rows:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains(&format!("Stopped commands in s{} second", second["number"])),
        "{}",
        printed(&output)
    );
    fixture.save_stopped_command(&first);
    let (output, rows) = fixture.pick_in(idle_path, &["resume"], first["id"].as_str().unwrap(), "");
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(rows.lines().count(), 1, "{rows}");
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains(&format!("Stopped commands in s{} first", first["number"])),
        "{}",
        printed(&output)
    );
    let refused = fixture.run(&["resume", &fixture.id("first"), &fixture.id("idle")]);
    assert!(!refused.status.success());
    let refused = fixture.run(&[
        "resume",
        &fixture.id("first"),
        &fixture.id("second"),
        "--execution",
        "any",
    ]);
    assert!(!refused.status.success());
    fixture.save_stopped_command(&first);
    fixture.save_stopped_command(&second);
    let picked = format!(
        "{} {}",
        first["id"].as_str().unwrap(),
        second["id"].as_str().unwrap()
    );
    let (output, _) = fixture.pick(&["resume"], &picked, "");
    assert!(output.status.success(), "{}", printed(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    for workspace in [&first, &second] {
        let label = format!(
            "s{} {}",
            workspace["number"],
            workspace["name"].as_str().unwrap()
        );
        assert!(
            stdout.contains(&format!("Stopped commands in {label}")),
            "{stdout}"
        );
    }
}

#[test]
fn repository_commands_pick_an_omitted_repository() {
    let fixture = Fixture::new();
    let id = fixture.ok(&["repo", "ls"])[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let missing = fixture.run(&["repo", "rm", "--yes"]);
    assert!(!missing.status.success());

    let (output, rows) = fixture.pick(&["repo", "config"], &id, "");
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.starts_with(&format!("{id}\t")), "{rows:?}");
    let (output, _) = fixture.pick(&["repo", "rename"], &id, "renamed\n");
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(fixture.ok(&["repo", "ls"])[0]["name"], "renamed");
    let (output, _) = fixture.pick(&["repo", "rm", "--yes"], &id, "");
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(fixture.ok(&["repo", "ls"]), serde_json::json!([]));
}

#[test]
fn omitted_repositories_come_from_the_current_checkout() {
    let fixture = Fixture::new();
    git(&fixture.repo, &["branch", "topic"]);
    let run = |args: &[&str]| {
        fixture
            .command()
            .args(args)
            .current_dir(&fixture.repo)
            .output()
            .unwrap()
    };
    let output = run(&["repo", "config"]);
    assert!(output.status.success(), "{}", printed(&output));
    let output = run(&["--json", "create", "--branch", "topic"]);
    assert!(output.status.success(), "{}", printed(&output));
    for args in [&["start"][..], &["repo", "rename"]] {
        assert!(!run(args).status.success(), "{args:?}");
    }
    let repo = fixture.repo.to_str().unwrap();
    let output = run(&["--json", "create", repo, "--branch", "fresh"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 2);
    let output = run(&["repo", "rename", repo, "renamed"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(fixture.ok(&["repo", "ls"])[0]["name"], "renamed");
}

#[test]
fn base_set_picks_a_workspace_of_the_same_repository() {
    let fixture = Fixture::new();
    let lower = fixture.add("lower");
    fixture.add("upper");
    let other = repository_with(fixture.root.path(), "other", &[("tracked", "other\n")]);
    fixture.ok(&["repo", "add", other.to_str().unwrap()]);
    let foreign = fixture.ok(&["create", other.to_str().unwrap(), "--branch", "foreign"]);
    let lower = lower["id"].as_str().unwrap();
    let (output, rows) = fixture.pick(
        &["branch", "base", "set", "--workspace", &fixture.id("upper")],
        lower,
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.contains(&format!("{lower}\t")), "{rows:?}");
    assert_eq!(rows.lines().count(), 1, "{rows:?}");
    assert!(!rows.contains(foreign["id"].as_str().unwrap()), "{rows}");
    assert_eq!(
        fixture.space(&fixture.id("upper"))["base_worktree"]["writers"][0]["name"],
        "lower"
    );
}

#[test]
fn work_lists_only_the_selected_repository() {
    let fixture = Fixture::new();
    fixture.add("local");
    let other = repository_with(fixture.root.path(), "other", &[("tracked", "other\n")]);
    fixture.ok(&["repo", "add", other.to_str().unwrap()]);
    fixture.ok(&["create", other.to_str().unwrap(), "--branch", "foreign"]);
    let names = |repository: &str| -> Vec<_> {
        fixture
            .ok(&["list", "--repo", repository])
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["name"].clone())
            .collect()
    };
    assert_eq!(names("other"), ["foreign"]);
    assert_eq!(names(fixture.repo.to_str().unwrap()), ["local"]);
    let unknown = fixture.run(&["list", "--repo", "missing"]);
    assert!(!unknown.status.success());
}

#[test]
fn work_lists_only_the_selected_statuses() {
    let fixture = Fixture::new();
    fixture.add("quiet");
    fixture.add("reviewed");
    fixture.ok(&["ready", "--space", &fixture.id("reviewed")]);
    let names = |statuses: &[&str]| -> Vec<_> {
        let mut args = vec!["list"];
        for status in statuses {
            args.extend(["--status", status]);
        }
        fixture
            .ok(&args)
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["name"].clone())
            .collect()
    };
    assert_eq!(names(&["inactive"]), ["quiet"]);
    assert_eq!(names(&["ready"]), ["reviewed"]);
    assert_eq!(names(&["inactive,ready"]), ["quiet", "reviewed"]);
    assert_eq!(names(&["failed", "ready"]), ["reviewed"]);
    assert!(names(&["working"]).is_empty());
    let listed = String::from_utf8(fixture.run(&["list", "--status", "inactive"]).stdout).unwrap();
    assert!(
        listed.contains("quiet") && !listed.contains("reviewed"),
        "{listed}"
    );
    assert!(
        !fixture
            .run(&["list", "--status", "unknown"])
            .status
            .success()
    );
}

#[test]
fn inbox_lists_untracked_worktrees_until_they_are_adopted() {
    let fixture = Fixture::new();
    let workspace = fixture.add("tracked");
    let root = Path::new(workspace["path"].as_str().unwrap())
        .parent()
        .unwrap()
        .to_owned();
    let stray = root.join("stray");
    git(
        &fixture.repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "stray",
            stray.to_str().unwrap(),
        ],
    );
    let untracked = |fixture: &Fixture| -> Vec<Value> {
        fixture
            .ok(&["inbox"])
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "untracked")
            .cloned()
            .collect()
    };
    // A listing skips a repository whose Git gate a background task holds,
    // so each read waits until the worktree is in it.
    let mut listed = Vec::new();
    wait_until("the untracked worktree in the inbox", || {
        listed = untracked(&fixture);
        !listed.is_empty()
    });
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(
        Path::new(listed[0]["worktree"]["path"].as_str().unwrap()),
        fs::canonicalize(&stray).unwrap()
    );
    wait_until("the untracked worktree in the inbox text", || {
        String::from_utf8(fixture.run(&["inbox"]).stdout)
            .unwrap()
            .contains("untracked")
    });
    let scoped = fixture
        .command()
        .args([
            "run",
            "--workspace",
            &fixture.id("tracked"),
            "--",
            support::shoal_binary(),
            "--json",
            "inbox",
        ])
        .output()
        .unwrap();
    assert!(scoped.status.success(), "{}", printed(&scoped));
    assert!(
        !String::from_utf8_lossy(&scoped.stdout).contains("untracked"),
        "{}",
        printed(&scoped)
    );

    fixture.ok(&["worktree", "add", "--adopt", stray.to_str().unwrap()]);
    assert!(untracked(&fixture).is_empty());
}

#[test]
fn inbox_lists_what_needs_the_user_by_kind() {
    let fixture = Fixture::new();
    set_repository_toml(&fixture, "[ports.web]\nrequires_approval=true\n");
    for name in ["reviewed", "waiter", "agent", "asker", "quiet"] {
        fixture.add(name);
    }
    assert_eq!(fixture.ok(&["inbox"]), serde_json::json!([]));
    assert_eq!(
        String::from_utf8(fixture.run(&["inbox"]).stdout).unwrap(),
        "Nothing needs you\n"
    );
    fixture.ok(&["ready", "--space", &fixture.id("reviewed")]);
    // The agent's state lasts while its execution runs, until `release`
    // exists; the loop's bound only keeps a failed test from leaving it behind.
    let release = fixture.root.path().join("release");
    let waiter_log = fixture.root.path().join("waiter.log");
    let mut waiter = fixture
        .command()
        .args([
            "run",
            "--workspace",
            &fixture.id("waiter"),
            "--",
            "sh",
            "-c",
        ])
        .arg(concat!(
            r#""$0" internal agent-state waiting && i=0 && "#,
            r#"until [ -e "$1" ] || [ $i -ge 3000 ]; do sleep 0.1; i=$((i + 1)); done"#
        ))
        .arg(support::shoal_binary())
        .arg(&release)
        .stdout(Stdio::null())
        .stderr(fs::File::create(&waiter_log).unwrap())
        .spawn()
        .unwrap();
    let mut last = Value::Null;
    let waiting = try_wait_for(|| {
        last = fixture.ok(&["inbox"]);
        (last.as_array().unwrap().len() == 2).then_some(())
    });
    if waiting.is_none() {
        let status = waiter.try_wait();
        let log = fs::read_to_string(&waiter_log).unwrap_or_default();
        panic!("timed out waiting for the waiting agent: waiter {status:?} {log}, inbox {last}");
    }
    pending_approval(scoped_command(
        &fixture,
        "agent",
        &["acquire", "port", "web", "--reason", "serve preview"],
    ));
    ask(
        &fixture,
        "asker",
        "Which database?",
        &[
            "Postgres or SQLite?",
            "--choice",
            "Postgres",
            "--choice",
            "SQLite",
            "--recommend",
            "SQLite",
        ],
    );

    let items = fixture.ok(&["inbox"]);
    let listed: Vec<_> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["kind"].as_str().unwrap())
        .collect();
    assert_eq!(listed, ["thread", "approval", "needs_input", "ready"]);
    assert_eq!(items[0]["thread"]["space"], "asker");
    assert_eq!(items[1]["request"]["space"], "agent");
    assert_eq!(items[2]["workspace"]["name"], "waiter");
    let text = String::from_utf8(fixture.run(&["inbox"]).stdout).unwrap();
    let rows: Vec<_> = text.lines().collect();
    assert_eq!(rows.len(), 4, "{text}");
    let (thread, request) = (
        &items[0]["thread"]["selector"],
        &items[1]["request"]["selector"],
    );
    assert!(
        rows[0].starts_with(&format!("thread {} ", thread.as_str().unwrap()))
            && rows[0].contains(" asker ")
            && rows[0].contains("Which database?")
            && rows[0].ends_with("SQLite"),
        "{text}"
    );
    assert!(
        rows[1].starts_with(&format!("approval {}  agent ", request.as_str().unwrap()))
            && rows[1].contains("serve preview"),
        "{text}"
    );
    assert_eq!(rows[2].trim_end(), "needs input      waiter");
    assert_eq!(rows[3].trim_end(), "ready            reviewed", "{text}");
    assert!(
        !fixture
            .run(&["inbox", "--repo", "missing"])
            .status
            .success()
    );
    fs::write(&release, "").unwrap();
    assert!(waiter.wait().unwrap().success());
}

#[test]
fn hold_release_picks_an_omitted_hold() {
    let fixture = Fixture::new();
    fixture.add("upper");
    let none = fixture.run(&["release", "hold", "--space", &fixture.id("upper")]);
    assert!(!none.status.success());
    fixture.ok(&[
        "acquire",
        "hold",
        "--space",
        &fixture.id("upper"),
        "--name",
        "review",
    ]);
    fixture.ok(&[
        "acquire",
        "hold",
        "--space",
        &fixture.id("upper"),
        "--name",
        "demo",
        "--reason",
        "show",
    ]);
    let (output, rows) = fixture.pick(
        &["release", "hold", "--space", &fixture.id("upper")],
        "demo",
        "",
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(
        rows.contains("demo\tdemo (show)") && rows.contains("review\t"),
        "{rows}"
    );
    let holds = fixture.ok(&["leases", "hold", "--space", &fixture.id("upper")]);
    assert_eq!(holds.as_array().unwrap().len(), 1);
    assert_eq!(holds[0]["name"], "review");
}

#[test]
fn config_show_picks_a_workspace_outside_any_checkout() {
    let fixture = Fixture::new();
    let workspace = fixture.add("configured");
    let id = workspace["id"].as_str().unwrap();
    let (output, rows) = fixture.pick(&["config", "show"], id, "");
    assert!(output.status.success(), "{}", printed(&output));
    assert!(rows.starts_with(&format!("{id}\t")), "{rows:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("agents.default"),
        "{}",
        printed(&output)
    );
}

#[test]
fn cd_always_picks_even_inside_a_workspace_and_cancel_does_not_navigate() {
    let fixture = Fixture::new();
    let first = fixture.add("first");
    let second = fixture.add("second");
    let mut broken = fixture.command();
    let failed = broken
        .args([
            "create",
            fixture.repo.to_str().unwrap(),
            "--branch",
            "missing",
            "--base",
            "not-a-ref",
        ])
        .output()
        .unwrap();
    assert!(!failed.status.success());
    let bin = fixture.root.path().join("bin");
    let fzf = bin.join("fzf");
    install_test_script(
        &fzf,
        "#!/bin/sh\ncat > \"$SHOAL_TEST_PICK_INPUT\"\n[ \"$SHOAL_TEST_PICK_ID\" != cancel ] || exit 130\nawk -F '\\t' -v id=\"$SHOAL_TEST_PICK_ID\" '$1 == id { print }' \"$SHOAL_TEST_PICK_INPUT\"\n",
    );
    let directive = fixture.root.path().join("cd-directive");
    let input = fixture.root.path().join("picker-input");
    for choice in [second["id"].as_str().unwrap(), "cancel"] {
        fs::write(&directive, "").unwrap();
        let (_master, slave) = pty::open();
        let output = fixture
            .command()
            .current_dir(first["path"].as_str().unwrap())
            .env("SHOAL_TEST_PICK_INPUT", &input)
            .env("SHOAL_TEST_PICK_ID", choice)
            .env("SHOAL_SHELL_DIRECTIVE", &directive)
            .arg("cd")
            .stdin(slave.try_clone().unwrap())
            .stderr(slave)
            .output()
            .unwrap();
        let choices = fs::read_to_string(&input).unwrap();
        assert!(choices.contains(first["id"].as_str().unwrap()), "{choices}");
        assert!(
            choices.contains(second["id"].as_str().unwrap()),
            "{choices}"
        );
        assert!(!choices.contains("missing"), "{choices}");
        if choice == "cancel" {
            assert!(!output.status.success());
            assert_eq!(fs::read_to_string(&directive).unwrap(), "");
        } else {
            assert!(output.status.success());
            assert_eq!(
                fs::read_to_string(&directive).unwrap().trim(),
                second["path"].as_str().unwrap()
            );
        }
    }
    let output = fixture
        .command()
        .current_dir(first["path"].as_str().unwrap())
        .args(["--json", "cd"])
        .output()
        .unwrap();
    assert!(!output.status.success());
}

#[test]
fn the_inbox_lists_untracked_worktrees_under_shoal_directories_only() {
    let fixture = Fixture::new();
    let owned = fixture.add("owned");
    let owned_path = Path::new(owned["path"].as_str().unwrap());
    let orphan = owned_path.parent().unwrap().join("nested/orphan");
    let outside = fixture.root.path().join("outside");
    for (path, branch) in [(&orphan, "orphan"), (&outside, "outside")] {
        git(
            &fixture.repo,
            &["worktree", "add", "-b", branch, path.to_str().unwrap()],
        );
    }
    fs::write(orphan.join("dirty"), "keep me").unwrap();
    // A listing skips a repository whose Git gate a background task holds.
    let mut paths = Vec::new();
    wait_until("the untracked worktree in the inbox", || {
        paths = fixture
            .ok(&["inbox"])
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "untracked")
            .map(|item| item["worktree"]["path"].as_str().unwrap().to_owned())
            .collect();
        !paths.is_empty()
    });
    assert_eq!(
        paths,
        [fs::canonicalize(&orphan).unwrap().to_str().unwrap()]
    );
    assert_eq!(fs::read_to_string(orphan.join("dirty")).unwrap(), "keep me");
    assert_eq!(fixture.ok(&["list"]).as_array().unwrap().len(), 1);
}

#[test]
fn outside_a_checkout_issue_open_picks_a_workspace_and_repo_commands_a_repository() {
    let fixture = Fixture::new();
    let workspace = fixture.add("linked");
    let repository = fixture.ok(&["repo", "ls"])[0].clone();
    let offered = |args: &[&str]| {
        let (_, rows) = fixture.pick(args, "none", "\n");
        rows.lines()
            .map(|row| row.split('\t').next().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        offered(&["issue", "open", "--title", "Bug", "--link"]),
        [workspace["id"].as_str().unwrap()]
    );
    for args in [
        &["label", "ls"][..],
        &["issue", "ls"],
        &["forge", "reactions"],
    ] {
        assert_eq!(
            offered(args),
            [repository["id"].as_str().unwrap()],
            "{args:?}"
        );
    }
}

#[test]
fn text_listings_show_numbers_rather_than_ids() {
    let fixture = Fixture::new();
    let repo = fixture.repo.to_str().unwrap();
    let first = fixture.add("first");
    let first = first["id"].as_str().unwrap();
    install_fake_agents(&fixture, &["claude"]);
    // A background launch needs zmx on the CLI's PATH.
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let start = ["start", repo, "--branch", "later", "--add-blocker", first];
    let started = fixture.run(&[&start[..], &["--agent", "claude"]].concat());
    assert!(started.status.success(), "{}", printed(&started));
    let queued = support::queued_entries(fixture.ok(&["queue"]));
    let entry = queued[0]["id"].as_str().unwrap();
    let space = queued[0]["space_id"].as_str().unwrap();
    let listed = fixture.ok(&["list"]);
    let workspaces = listed.as_array().unwrap_or_else(|| panic!("{listed}"));
    let later = (workspaces.iter()).find(|workspace| workspace["id"] == space);
    let number = format!("s{}", later.unwrap_or_else(|| panic!("{listed}"))["number"]);
    let text = |args: &[&str]| {
        let output = fixture.command().arg("--text").args(args).output().unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        String::from_utf8(output.stdout).unwrap()
    };

    let queue = text(&["queue", "--print"]);
    assert!(!queue.contains(entry), "{queue}");
    let leads = |line: &str| line.split_whitespace().nth(1) == Some(number.as_str());
    assert!(queue.lines().any(leads), "space {number}:\n{queue}");

    fixture.ok(&["rm", "--wait", first, "--yes"]);
    let removed = text(&["restore"]);
    assert!(!removed.contains(first), "{removed}");
    let named = |line: &str| line.trim_start().starts_with("first ");
    assert!(removed.lines().any(named), "{removed}");
}

#[test]
fn selectors_complete_with_their_entities_names_and_an_owners_items() {
    let fixture = Fixture::new();
    fixture.add("first");
    let space = fixture.id("first");
    let body = ["--space", space.as_str(), "--body", "Postgres?"];
    fixture.ok(&[&["thread", "open", "Which database?"][..], &body].concat());
    let complete = |words: &[&str]| {
        let output = fixture
            .command()
            .arg("--")
            .args(words)
            .env("SHOAL_COMPLETE", "zsh")
            .env("_CLAP_COMPLETE_INDEX", (words.len() - 1).to_string())
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        String::from_utf8(output.stdout).unwrap()
    };
    let spaces = complete(&["shoal", "status", "s"]);
    assert!(spaces.lines().any(|line| line == "s1:first"), "{spaces}");
    let repositories = complete(&["shoal", "status", "r"]);
    assert!(
        repositories.lines().any(|line| line.starts_with("r1:")),
        "{repositories}"
    );
    let owned = complete(&["shoal", "view", "s1/"]);
    assert!(
        owned.lines().any(|line| line == "s1/t1:Which database?"),
        "{owned}"
    );
    assert!(owned.lines().any(|line| line == "s1/progress"), "{owned}");
}
