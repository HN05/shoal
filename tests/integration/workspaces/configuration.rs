use super::*;
#[cfg(target_os = "macos")]
use {
    super::fixture::{FORGEJO_HOST, NO_GRACE, UNSETTLED},
    support::fixture::HOST_INDEPENDENT,
};

#[test]
fn config_show_reports_effective_values_and_their_layers() {
    let fixture = Fixture::with_config(Some(
        "agents.default = 'claude'\nagents.effort = 'high'\nagents.profiles.codex.model = 'global'\n[commands]\nglobal = ['global']\nshared = ['global']\n\
         [cleanup.auto]\nenabled = false\n[ports]\nstart = 2000\nend = 6000\n",
    ));

    fs::write(
        fixture.repo.join(".shoal.toml"),
        "hooks.post_setup = 'checkout/attach'\n",
    )
    .unwrap();
    let checkout = fixture
        .command()
        .current_dir(&fixture.repo)
        .args(["--json", "config", "show", "--repo", "r."])
        .output()
        .unwrap();
    assert!(checkout.status.success());
    let checkout: Value = serde_json::from_slice(&checkout.stdout).unwrap();
    let checkout_entry = checkout
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["key"] == "hooks.post_setup")
        .unwrap();
    assert_eq!(checkout_entry["value"], "checkout/attach");
    assert_eq!(checkout_entry["layer"], "worktree_file");
    fs::remove_file(fixture.repo.join(".shoal.toml")).unwrap();

    let workspace = fixture.add("layered-config");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(
        path.join(".shoal.toml"),
        "setup.command = 'scripts/setup'\nagents.profiles.codex.model = 'work'\n[commands]\nworktree = ['worktree']\nshared = ['worktree']\n\
         [ports]\nstart = 3000\n[ports.web]\nenv = 'WORKTREE_PORT'\n",
    )
    .unwrap();
    let saved = fixture.root.path().join("saved-config.toml");
    fs::write(
        &saved,
        "agents.default = 'codex'\nagents.profiles.codex.effort = 'low'\n[commands]\nshared = ['saved']\n[ports]\nend = 4000\n",
    )
    .unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &saved);

    let report = fixture.ok(&["config", "show", &fixture.id("layered-config")]);
    let entry = |key: &str| {
        report
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["key"] == key)
            .unwrap()
    };
    for (key, value, layer) in [
        ("agents.default", serde_json::json!("codex"), "local_config"),
        ("agents.effort", serde_json::json!("high"), "global_config"),
        (
            "agents.profiles.codex.model",
            serde_json::json!("work"),
            "worktree_file",
        ),
        (
            "agents.profiles.codex.effort",
            serde_json::json!("low"),
            "local_config",
        ),
        (
            "commands.shared",
            serde_json::json!(["saved"]),
            "local_config",
        ),
        ("ports.start", serde_json::json!(3000), "worktree_file"),
        ("ports.end", serde_json::json!(4000), "local_config"),
        (
            "commands.global",
            serde_json::json!(["global"]),
            "global_config",
        ),
        (
            "cleanup.auto.idle_minutes",
            serde_json::json!(10),
            "built_in_default",
        ),
    ] {
        assert_eq!(entry(key)["value"], value, "{key}");
        assert_eq!(entry(key)["layer"], layer, "{key}");
    }

    let repository = fixture.ok(&["config", "show", "--repo", fixture.repo.to_str().unwrap()]);
    let entry = |key: &str| {
        repository
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["key"] == key)
            .unwrap()
    };
    assert_eq!(entry("agents.default")["value"], "codex");
    assert_eq!(entry("agents.default")["layer"], "local_config");
}

#[test]
fn the_daemon_alerts_about_global_config_problems_on_start_and_reload() {
    let environment = |fixture: &Fixture| -> Vec<String> {
        fixture
            .ok(&["alert", "list", "--keep-unread"])
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["kind"] == "environment_problem")
            .map(|event| event["message"].as_str().unwrap().to_owned())
            .collect()
    };
    let reported = |fixture: &Fixture, setting: &str| {
        environment(fixture)
            .iter()
            .any(|message| message.contains(setting))
    };
    let fixture = Fixture::with_config(Some(
        "rules.worker.text = 'You are working in Shoal workspace {workspace} on branch {branch} at {path}.'\n",
    ));
    // The startup check reads the config before it records its alerts, so
    // this one shows it is past reading by the time the config changes.
    wait_until("the startup environment alert", || {
        reported(&fixture, "rules.worker.text")
    });
    // A problem added later is reported only by the reload. A root inside a
    // file cannot be created.
    let root_file = tempfile::NamedTempFile::new().unwrap();
    fs::write(
        fixture.root.path().join(".config/shoal/config.toml"),
        format!(
            "machine.root_dir = {:?}\n",
            root_file.path().join("repos").to_str().unwrap()
        ),
    )
    .unwrap();
    assert!(!reported(&fixture, "root_dir"));
    fixture.ok(&["config", "reload"]);
    wait_until("the reload environment alert", || {
        reported(&fixture, "root_dir")
    });
}

#[test]
#[cfg(target_os = "macos")]
fn global_config_changes_reload_a_running_daemon() {
    let fixture = Fixture::with_tools(None, true);
    fixture.add("worker");
    let policy =
        || fixture.ok(&["catalog", "sim", "--workspace", &fixture.id("worker")])["policy"].clone();
    assert!(policy()["default"].is_null());
    let result = fixture.ok(&[
        "config",
        "set",
        "machine.simulators.profiles.phone.device",
        "iPhone 17",
        "machine.simulators.profiles.phone.runtime",
        "iOS 27",
        "machine.simulators.default",
        "phone",
    ]);
    assert_eq!(result["daemon_reloaded"], true);
    assert_eq!(policy()["default"], "phone");
    let catalog = fixture.ok(&["catalog", "--workspace", &fixture.id("worker")]);
    assert_eq!(catalog["simulators"]["policy"], policy());
    let config = fixture.root.path().join(".config/shoal/config.toml");
    let edited = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        format!("{edited}\n[machine.simulators]\nmax_booted = 0\n"),
    )
    .unwrap();
    assert!(fixture.run(&["config", "reload"]).status.success());
    assert!(policy()["default"].is_null());
    fs::write(
        &config,
        format!("{NO_GRACE}{UNSETTLED}{FORGEJO_HOST}{HOST_INDEPENDENT}"),
    )
    .unwrap();
    assert!(fixture.run(&["config", "reload"]).status.success());
    assert!(policy()["default"].is_null());
}

#[test]
fn inline_repository_config_resolves_relative_paths_in_the_callers_directory() {
    let fixture = Fixture::new();
    let output = fixture
        .command()
        .current_dir(&fixture.repo)
        .args([
            "--json",
            "config",
            "set",
            "agents.default",
            "claude",
            "--repo",
            ".",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        result["config"],
        fixture.ok(&["repo", "config", fixture.repo.to_str().unwrap()])["path"]
    );
}

#[test]
fn inline_repository_config_edits_preserve_layers_and_serialize_updates() {
    let mut fixture = Fixture::new();
    commit_resource_config(&fixture.repo, "agents.default = 'codex'\n");
    fixture.add("worker");
    let repo = fixture.ok(&["repo", "ls"])[0].clone();
    let id = repo["id"].as_str().unwrap();
    let edited = fixture.ok(&["config", "set", "agents.default", "claude", "--repo", id]);
    let saved = fixture.ok(&["repo", "config", id]);
    assert_eq!(edited["config"], saved["path"]);
    let agent = || {
        fixture
            .ok(&["config", "show", &fixture.id("worker")])
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["key"] == "agents.default")
            .unwrap()
            .clone()
    };
    assert_eq!(agent()["value"], "claude");
    assert_eq!(agent()["layer"], "local_config");
    for (key, value) in [
        ("cleanup.auto.enabled", "maybe"),
        ("root_dir", "/tmp/no"),
        ("default_agnet", "codex"),
        ("agents.profiles.claude.prompt_cache_minutes", "0"),
        ("agents.profiles.loop.base", "loop"),
        ("agents.profiles.claude.resume", "['--resume']"),
    ] {
        assert!(
            !fixture
                .run(&["config", "set", key, value, "--repo", id])
                .status
                .success(),
            "{key} = {value}"
        );
        assert_eq!(fixture.ok(&["repo", "config", id]), saved);
    }
    assert!(
        !fixture
            .run(&[
                "config",
                "set",
                "cleanup.auto.idle_minutes",
                "30",
                "cleanup.auto.enabled",
                "maybe",
                "--repo",
                id,
            ])
            .status
            .success()
    );
    assert_eq!(fixture.ok(&["repo", "config", id]), saved);
    fixture.ok(&[
        "config",
        "set",
        "cleanup.auto.idle_minutes",
        "30",
        "agents.default",
        "claude",
        "--repo",
        id,
    ]);
    fixture.ok(&["config", "unset", "cleanup", "agents.default", "--repo", id]);
    assert_eq!(agent()["value"], "codex");
    assert_eq!(agent()["layer"], "worktree_file");
    assert_eq!(
        fs::read_to_string(fixture.repo.join(".shoal.toml")).unwrap(),
        "agents.default = 'codex'\n"
    );
    thread::scope(|scope| {
        for index in 0..8 {
            let fixture = &fixture;
            scope.spawn(move || {
                fixture.ok(&[
                    "config",
                    "set",
                    &format!("commands.check{index}"),
                    "['true']",
                    "--repo",
                    id,
                ]);
            });
        }
    });
    let saved = fixture.ok(&["repo", "config", id]);
    let config: toml::Value = toml::from_str(saved["toml"].as_str().unwrap()).unwrap();
    assert_eq!(config["commands"].as_table().unwrap().len(), 8);
    fixture.restart();
    assert_eq!(fixture.ok(&["repo", "config", id]), saved);
}

#[test]
fn local_config_is_a_file_shared_by_every_workspace_and_read_in_place() {
    let mut fixture = Fixture::new();
    let first = fixture.add("first");
    let repo = fixture.ok(&["repo", "ls"])[0].clone();
    let id = repo["id"].as_str().unwrap();
    let shown = fixture.ok(&["repo", "config", id]);
    assert!(shown["toml"].is_null());
    let local = PathBuf::from(shown["path"].as_str().unwrap());
    assert!(local.ends_with(".shoal/config.toml"));
    assert_eq!(
        local.parent().unwrap().parent().unwrap(),
        Path::new(first["path"].as_str().unwrap()).parent().unwrap()
    );
    let input = fixture.root.path().join("local.toml");
    let text = "# Local preferences\n[ports.web]\nenv='LOCAL_PORT'\n[resources.lock]\ncapacity=1\n";
    fs::write(&input, text).unwrap();
    let saved = fixture.save_local_config(id, &input);
    assert_eq!(saved["toml"], text);
    let printed = fixture.run(&["repo", "config", id]).stdout;
    assert_eq!(
        String::from_utf8(printed).unwrap(),
        format!("{}\n{text}", local.display())
    );
    fixture.ok(&["repo", "rename", id, "renamed"]);
    fixture.restart();
    assert_eq!(fixture.ok(&["repo", "config", "renamed"]), saved);
    fixture.add("second");
    for path in [&fixture.repo, Path::new(first["path"].as_str().unwrap())] {
        assert!(git(path, &["status", "--porcelain"]).is_empty());
        assert!(!path.join(".shoal.toml").exists());
        assert!(!path.join(".shoal").exists());
    }
    for name in ["first", "second"] {
        assert_eq!(
            fixture.ok(&["catalog", "port", "--workspace", &fixture.id(name)])["configured"]["web"]
                ["env"],
            "LOCAL_PORT"
        );
    }

    let edited = fixture.ok(&["config", "set", "ports.web.env", "EDITED", "--repo", id]);
    assert_eq!(edited["config"], local.to_str().unwrap());
    assert_eq!(
        fs::read_to_string(local.with_extension("toml.backup")).unwrap(),
        text
    );
    assert!(
        fs::read_to_string(&local)
            .unwrap()
            .starts_with("# Local preferences\n")
    );
    assert_eq!(
        fixture.ok(&["catalog", "port", "--workspace", &fixture.id("first")])["configured"]["web"]
            ["env"],
        "EDITED"
    );
    for (key, value) in [
        ("ports.web.port", "0"),
        ("resources.lock.capacity", "0"),
        ("unknown", "true"),
    ] {
        let before = fs::read_to_string(&local).unwrap();
        assert!(
            !fixture
                .run(&["config", "set", key, value, "--repo", id])
                .status
                .success()
        );
        assert_eq!(fs::read_to_string(&local).unwrap(), before);
    }

    let path = Path::new(first["path"].as_str().unwrap());
    fs::write(
        path.join(".shoal.toml"),
        "[ports.checked_in]\nenv='CHECKED_IN'\n",
    )
    .unwrap();
    let configured =
        fixture.ok(&["catalog", "port", "--workspace", &fixture.id("first")])["configured"].clone();
    assert_eq!(configured.as_object().unwrap().len(), 2);
    assert_eq!(configured["web"]["env"], "EDITED");
    assert_eq!(configured["checked_in"]["env"], "CHECKED_IN");
    fs::write(&local, "invalid TOML").unwrap();
    let configured =
        fixture.ok(&["catalog", "port", "--workspace", &fixture.id("first")])["configured"].clone();
    assert_eq!(configured.as_object().unwrap().len(), 1);
    assert_eq!(configured["checked_in"]["env"], "CHECKED_IN");
    assert_eq!(fs::read_to_string(&local).unwrap(), "invalid TOML");
    fs::write(&local, "").unwrap();
    let configured =
        fixture.ok(&["catalog", "port", "--workspace", &fixture.id("first")])["configured"].clone();
    assert_eq!(configured.as_object().unwrap().len(), 1);
    assert_eq!(configured["checked_in"]["env"], "CHECKED_IN");
    assert!(fixture.clear_local_config(id)["toml"].is_null());
}

#[test]
fn local_config_scripts_live_beside_it_and_go_with_the_repository() {
    let fixture = Fixture::new();
    let repo = fixture.ok(&["repo", "ls"])[0].clone();
    let id = repo["id"].as_str().unwrap();
    let local = PathBuf::from(
        fixture.ok(&["repo", "config", id])["path"]
            .as_str()
            .unwrap(),
    );
    let directory = local.parent().unwrap();
    fs::create_dir_all(directory).unwrap();
    install_hook_script(
        directory.join("pre-setup.sh"),
        "touch \"$PWD/pre-setup-ran\"\n",
    );
    fs::write(&local, "hooks.pre_setup = 'pre-setup.sh'\n").unwrap();
    let workspace = fixture.add("scripted");
    assert!(
        Path::new(workspace["path"].as_str().unwrap())
            .join("pre-setup-ran")
            .exists()
    );
    let other_path = fixture.root.path().join("other-repo");
    fs::create_dir(&other_path).unwrap();
    git(&other_path, &["init", "-b", "main"]);
    let other = fixture.ok(&["repo", "add", other_path.to_str().unwrap()]);
    assert!(fixture.ok(&["repo", "config", other["id"].as_str().unwrap()])["toml"].is_null());
    fixture.ok(&["rm", "--wait", &fixture.id("scripted"), "--yes"]);
    fixture.ok(&["repo", "rm", id, "--yes"]);
    assert!(!directory.exists());
    assert_eq!(fixture.ok(&["repo", "ls"]).as_array().unwrap().len(), 1);
}

#[test]
fn git_profiles_layer_and_isolate_worktree_settings_before_setup() {
    let fixture = Fixture::with_config(Some(
        "git_profile = 'personal'\n[machine.git_profiles.personal]\nuser.email = 'personal@example.invalid'\n\
         [machine.git_profiles.work]\nuser.name = 'Work Name'\nuser.email = 'work@example.invalid'\ncommit.gpgsign = false\n",
    ));
    git(
        &fixture.repo,
        &["config", "user.email", "main@example.invalid"],
    );
    let personal = fixture.add("personal");
    let personal_path = Path::new(personal["path"].as_str().unwrap());
    assert_eq!(
        git(personal_path, &["config", "user.email"]).trim(),
        "personal@example.invalid"
    );
    install_test_script(
        fixture.repo.join("setup.sh"),
        "#!/bin/sh\ngit config user.email > setup-email\n",
    );
    commit_resource_config(
        &fixture.repo,
        "git_profile = 'work'\nsetup.command = 'setup.sh'\n",
    );
    let work = fixture.add("work");
    let work_path = Path::new(work["path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(work_path.join("setup-email"))
            .unwrap()
            .trim(),
        "work@example.invalid"
    );
    assert_eq!(
        git(work_path, &["config", "--worktree", "commit.gpgsign"]).trim(),
        "false"
    );
    assert_eq!(
        git(&fixture.repo, &["config", "user.email"]).trim(),
        "main@example.invalid"
    );
    assert_eq!(
        git(personal_path, &["config", "user.email"]).trim(),
        "personal@example.invalid"
    );
    let saved = fixture.root.path().join("local.toml");
    fs::write(&saved, "git_profile = 'personal'\n").unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &saved);
    git(&fixture.repo, &["branch", "existing"]);
    let existing = fixture.ok(&[
        "create",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "existing",
    ]);
    let existing_path = Path::new(existing["path"].as_str().unwrap());
    assert_eq!(
        git(existing_path, &["config", "user.email"]).trim(),
        "personal@example.invalid"
    );
    git(
        existing_path,
        &[
            "config",
            "--worktree",
            "user.email",
            "edited@example.invalid",
        ],
    );
    fixture.ok(&[
        "create",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "existing",
    ]);
    assert_eq!(
        git(existing_path, &["config", "user.email"]).trim(),
        "edited@example.invalid"
    );
}

#[test]
fn git_profiles_leave_unselected_repositories_alone_and_skip_missing_profiles() {
    let fixture = Fixture::new();
    let plain = fixture.add("plain");
    assert!(
        !Path::new(plain["checkout"]["git_dir"].as_str().unwrap())
            .join("config.worktree")
            .exists()
    );
    assert_eq!(
        git(
            &fixture.repo,
            &[
                "config",
                "--default",
                "false",
                "--get",
                "extensions.worktreeConfig"
            ]
        )
        .trim(),
        "false"
    );
    commit_resource_config(&fixture.repo, "git_profile = 'missing'\n");
    let workspace = fixture.ok(&[
        "create",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "unknown",
    ]);
    let git_dir = Path::new(workspace["checkout"]["git_dir"].as_str().unwrap());
    assert!(!git_dir.join("config.worktree").exists());
    let check = fixture.run(&[
        "config",
        "check",
        fixture.repo.join(".shoal.toml").to_str().unwrap(),
    ]);
    assert!(!check.status.success());
    let text = String::from_utf8_lossy(&check.stdout);
    assert!(text.contains("missing"), "{text}");
}

#[test]
fn git_profile_flag_overrides_config_for_new_and_existing_branches() {
    let fixture = Fixture::with_config(Some(
        "[machine.git_profiles.manual]\nuser.email = 'manual@example.invalid'\n",
    ));
    commit_resource_config(&fixture.repo, "git_profile = 'missing'\n");
    git(&fixture.repo, &["branch", "existing-profile"]);
    for name in ["new-profile", "existing-profile"] {
        let args = [
            "create",
            fixture.repo.to_str().unwrap(),
            "--branch",
            name,
            "--git-profile",
            "manual",
        ];
        let workspace = fixture.ok(&args);
        let path = Path::new(workspace["path"].as_str().unwrap());
        assert_eq!(
            git(path, &["config", "user.email"]).trim(),
            "manual@example.invalid"
        );
        let output = fixture.run(&[
            "create",
            fixture.repo.to_str().unwrap(),
            "--branch",
            name,
            "--git-profile",
            "manual",
        ]);
        assert!(!output.status.success());
        assert_eq!(
            git(path, &["config", "user.email"]).trim(),
            "manual@example.invalid"
        );
    }
    let before = fixture.ok(&["list"]);
    let output = fixture.run(&[
        "create",
        fixture.repo.to_str().unwrap(),
        "--branch",
        "bad-profile",
        "--git-profile",
        "unknown",
    ]);
    assert!(!output.status.success());
    assert_eq!(fixture.ok(&["list"]), before);
    assert!(git(&fixture.repo, &["branch", "--list", "bad-profile"]).is_empty());
}

#[test]
fn agent_git_profile_applies_only_to_agent_processes() {
    let fixture = Fixture::with_config(Some(
        "[machine.git_profiles.agent]\nuser.name = 'Agent Name'\nuser.email = 'agent@example.invalid'\n",
    ));
    git(
        &fixture.repo,
        &["config", "user.email", "main@example.invalid"],
    );
    let workspace = fixture.add("agent-git");
    let worktree = Path::new(workspace["path"].as_str().unwrap());
    let commands = "[agents.profiles.claude]\ncommand = ['sh', '-c', 'git config user.email; git config core.abbrev; git var GIT_AUTHOR_IDENT; git var GIT_COMMITTER_IDENT']\n";
    fs::write(
        worktree.join(".shoal.toml"),
        format!("{commands}[agents]\ngit_profile = 'agent'\n"),
    )
    .unwrap();
    let output = fixture
        .command()
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.abbrev")
        .env("GIT_CONFIG_VALUE_0", "12")
        .env("GIT_AUTHOR_EMAIL", "inherited@example.invalid")
        .env("GIT_COMMITTER_NAME", "Inherited Name")
        .args([
            "start",
            "--in",
            &fixture.id("agent-git"),
            "--here",
            "--agent",
            "claude",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 4, "{stdout}");
    assert_eq!(lines[..2], ["agent@example.invalid", "12"], "{stdout}");
    for ident in &lines[2..] {
        assert!(
            ident.starts_with("Agent Name <agent@example.invalid> "),
            "{stdout}"
        );
    }
    let output = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("agent-git"),
        "--",
        "git",
        "config",
        "user.email",
    ]);
    assert!(output.status.success());
    assert_eq!(output.stdout, b"main@example.invalid\n");
    fs::write(
        worktree.join(".shoal.toml"),
        format!("{commands}[agents]\ngit_profile = 'missing'\n"),
    )
    .unwrap();
    let output = fixture.run(&[
        "start",
        "--in",
        &fixture.id("agent-git"),
        "--here",
        "--agent",
        "claude",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.starts_with("main@example.invalid\n"), "{stdout}");
}

#[test]
fn agents_git_over_https_uses_the_hosts_agent_token() {
    let fixture = Fixture::with_config(Some(
        "[machine.forges.\"git.example.com\"]\ntype = \"forgejo\"\nagent_token = \"agenttoken\"\n",
    ));
    let saved = fixture.root.path().join("git-credentials");
    fs::write(&saved, "https://me:usertoken@git.example.com\n").unwrap();
    let store = format!("store --file={}", saved.display());
    git(&fixture.repo, &["config", "credential.helper", &store]);
    let workspace = fixture.add("agent-login");
    let worktree = Path::new(workspace["path"].as_str().unwrap());
    let fill = "printf 'protocol=https\\nhost=git.example.com\\n\\n' | GIT_TERMINAL_PROMPT=0 git credential fill";
    let approve = "printf 'protocol=https\\nhost=git.example.com\\nusername=token\\npassword=agenttoken\\n\\n' | git credential approve";
    fs::write(
        worktree.join(".shoal.toml"),
        format!("[agents.profiles.claude]\ncommand = ['sh', '-c', \"{fill}; {approve}\"]\n"),
    )
    .unwrap();

    let agent = fixture.run(&[
        "start",
        "--in",
        &fixture.id("agent-login"),
        "--here",
        "--agent",
        "claude",
    ]);
    let other = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("agent-login"),
        "--",
        "sh",
        "-c",
        fill,
    ]);

    assert!(agent.status.success(), "{}", printed(&agent));
    let stdout = String::from_utf8(agent.stdout).unwrap();
    assert!(stdout.contains("password=agenttoken\n"), "{stdout}");
    assert_eq!(
        fs::read_to_string(&saved).unwrap(),
        "https://me:usertoken@git.example.com\n"
    );
    assert!(other.status.success(), "{}", printed(&other));
    let stdout = String::from_utf8(other.stdout).unwrap();
    assert!(stdout.contains("password=usertoken\n"), "{stdout}");
}

#[test]
fn reload_prints_skipped_settings_even_when_the_alert_was_already_reported() -> anyhow::Result<()> {
    let fixture = Fixture::new();
    let path = fixture.root.path().join(".config/shoal/shared/config.toml");
    fs::create_dir_all(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("config has no parent"))?,
    )?;
    let broken = "[machine.agents.claude]\nskill_dir = '~/skills'\n";
    fs::write(&path, broken)?;
    let mut reload_message = String::new();
    for _ in 0..2 {
        let output = fixture.run(&["config", "reload"]);
        assert!(output.status.success(), "{}", printed(&output));
        let stderr = String::from_utf8(output.stderr)?;
        assert!(stderr.contains("machine.agents"), "{stderr}");
        assert!(stderr.contains("agents.profiles"), "{stderr}");
        assert!(stderr.contains(&path.display().to_string()), "{stderr}");
        assert!(stderr.contains("1 | [machine.agents.claude]"), "{stderr}");
        assert!(stderr.contains("^^^^^^"), "{stderr}");
        reload_message = stderr;
    }
    let alerts = fixture.ok(&["alert", "list", "--keep-unread"]);
    let alerts = alerts
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("alerts are not an array"))?;
    assert_eq!(
        alerts
            .iter()
            .filter(|alert| alert["kind"] == "config_ignored")
            .count(),
        1,
        "{alerts:?}"
    );
    let message = alerts
        .iter()
        .find(|alert| alert["kind"] == "config_ignored")
        .and_then(|alert| alert["message"].as_str())
        .ok_or_else(|| anyhow::anyhow!("missing config alert message"))?;
    assert_eq!(message.trim(), reload_message.trim());
    let show = fixture.run(&[
        "config",
        "show",
        "--repo",
        fixture
            .repo
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("repository path is not UTF-8"))?,
    ]);
    assert!(show.status.success(), "{}", printed(&show));
    let warnings = String::from_utf8(show.stderr)?;
    assert!(warnings.contains(message), "{warnings}");
    assert_eq!(fs::read_to_string(&path)?, broken);
    fs::write(path, "")?;
    let output = fixture.run(&["config", "reload"]);
    assert!(output.status.success(), "{}", printed(&output));
    let stderr = String::from_utf8(output.stderr)?;
    assert!(!stderr.contains("machine.agents"), "{stderr}");
    Ok(())
}

#[test]
fn scoped_reload_never_returns_credentials_from_inline_config_errors() -> anyhow::Result<()> {
    let fixture = Fixture::new();
    fixture.add("worker");
    let path = fixture.root.path().join(".config/shoal/shared/config.toml");
    fs::create_dir_all(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("config has no parent"))?,
    )?;
    let token = "private-token-for-scoped-reload";
    fs::write(
        &path,
        format!(
            "[machine]\nforges = {{ 'diagnostic.example' = {{ user_token = '{token}', unknown = true }} }}\n"
        ),
    )?;
    let output = scoped_command(&fixture, "worker", &["config", "reload"]);
    assert!(output.status.success(), "{}", printed(&output));
    let stderr = String::from_utf8(output.stderr)?;
    assert!(stderr.contains("unknown"), "{stderr}");
    assert!(stderr.contains("user_token = ****"), "{stderr}");
    assert!(!stderr.contains(token), "{stderr}");
    let stdout = String::from_utf8(output.stdout)?;
    assert!(!stdout.contains(token), "{stdout}");
    Ok(())
}

#[test]
fn scoped_reload_redacts_wrong_shaped_and_cross_layer_credential_reasons() -> anyhow::Result<()> {
    let fixture = Fixture::new();
    fixture.add("worker");
    let directory = fixture.root.path().join(".config/shoal");
    let global = directory.join("config.toml");
    let shared = directory.join("shared/config.toml");
    let original = fs::read_to_string(&global)?;
    fs::create_dir_all(directory.join("shared"))?;
    let token = "private-token-for-scoped-layered-reload";
    for (own, below) in [
        (format!("[secrets]\nHOOK = '{token}'\n"), String::new()),
        (
            "[machine.forges.\"diagnostic.example\"]\ntype = { same_as = 'user_token' }\n".into(),
            format!("[machine.forges.\"diagnostic.example\"]\nuser_token = '{token}'\n"),
        ),
    ] {
        fs::write(&global, format!("{original}\n{own}"))?;
        fs::write(&shared, below)?;
        let output = scoped_command(&fixture, "worker", &["config", "reload"]);
        assert!(output.status.success(), "{}", printed(&output));
        let stderr = String::from_utf8(output.stderr)?;
        assert!(stderr.contains("[redacted]"), "{stderr}");
        assert!(!stderr.contains(token), "{stderr}");
        let stdout = String::from_utf8(output.stdout)?;
        assert!(!stdout.contains(token), "{stdout}");
    }
    Ok(())
}
