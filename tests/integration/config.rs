use crate::support;

use support::{printed, pty};

use std::{fs, path::Path, process::Command};

fn command(home: &Path) -> Command {
    let mut command = support::cli(home);
    command.env("XDG_CONFIG_HOME", home.join("xdg"));
    command
}

#[test]
fn inline_edits_validate_preserve_comments_and_work_without_a_daemon() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("xdg/shoal/config.toml");
    let run = |args: &[&str]| command(home.path()).args(args).output().unwrap();
    let output = run(&["--json", "config", "set", "agents.default", "codex"]);
    assert!(output.status.success(), "{}", printed(&output));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["config"], config.to_str().unwrap());
    assert!(result["backup"].is_null());
    assert_eq!(result["daemon_reloaded"], false);
    let original =
        "# policy\nagents.default = 'codex' # chosen\n[ports]\nstart = 3000\nend = 4000\n";
    fs::write(&config, original).unwrap();
    let output = run(&["config", "set", "agents.default", "claude"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        fs::read_to_string(config.with_extension("toml.backup")).unwrap(),
        original
    );
    let saved = fs::read_to_string(&config).unwrap();
    assert!(saved.contains("# chosen"), "{saved}");
    assert!(saved.contains("# policy"), "{saved}");
    for args in [
        vec!["config", "set", "ports.start", "5000"],
        vec!["config", "set", "cleanup.auto.enabled", "maybe"],
        vec!["config", "set", "default_agnet", "codex"],
        vec!["config", "unset", "missing"],
        vec!["config", "set", "agents.default", "claude", "ports.start"],
        vec!["config", "unset", "agents.default", "missing"],
    ] {
        assert!(!run(&args).status.success(), "{args:?}");
        assert_eq!(fs::read_to_string(&config).unwrap(), saved);
        assert_eq!(
            fs::read_to_string(config.with_extension("toml.backup")).unwrap(),
            original
        );
    }
    assert!(run(&["config", "unset", "agents.default"]).status.success());
    let written = fs::read_to_string(&config).unwrap();
    assert!(!written.contains("agents.default"), "{written}");
    assert!(!home.path().join("state").exists());
}

#[test]
fn shared_and_named_agent_edits_round_trip_and_old_paths_fail() {
    let home = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| command(home.path()).args(args).output().unwrap();
    let config = home.path().join("xdg/shoal/config.toml");
    let output = run(&[
        "config",
        "set",
        "gate.agent",
        "codex",
        "agents.effort",
        "high",
        "agents.profiles.claude.effort",
        "xhigh",
    ]);
    assert!(output.status.success(), "{}", printed(&output));
    let check = run(&["config", "check"]);
    assert!(check.status.success(), "{}", printed(&check));
    let saved = fs::read_to_string(&config).unwrap();
    let values: toml::Value = toml::from_str(&saved).unwrap();
    assert_eq!(
        values["agents"]["profiles"]["claude"]["effort"].as_str(),
        Some("xhigh")
    );
    for args in [
        &["config", "set", "agents.claude.effort", "low"][..],
        &["config", "unset", "agents.claude.effort"],
    ] {
        let output = run(args);
        let message = printed(&output).to_string();
        assert!(
            !output.status.success() && message.contains("agents.profiles.claude"),
            "{message}"
        );
        assert_eq!(fs::read_to_string(&config).unwrap(), saved);
    }
    let output = run(&["config", "unset", "agents.profiles.claude.effort"]);
    assert!(output.status.success(), "{}", printed(&output));
    let saved = fs::read_to_string(&config).unwrap();
    let values: toml::Value = toml::from_str(&saved).unwrap();
    assert_eq!(values["gate"]["agent"].as_str(), Some("codex"));
    assert_eq!(values["agents"]["effort"].as_str(), Some("high"));
    assert!(!saved.contains("xhigh"), "{saved}");
    fs::write(config, "agent.effort = 'low'").unwrap();
    let output = run(&["config", "check"]);
    let message = printed(&output).to_string();
    assert!(
        !output.status.success() && message.contains("agents.profiles"),
        "{message}"
    );
}

#[test]
fn scoped_inline_edits_leave_config_untouched() {
    let home = tempfile::tempdir().unwrap();
    for args in [
        vec!["config", "set", "agents.default", "codex"],
        vec!["config", "unset", "agents.default"],
    ] {
        let output = command(home.path())
            .args(args)
            .env("SHOAL_SCOPE_TOKEN", "test-scope")
            .output()
            .unwrap();
        assert!(!output.status.success());
    }
    assert!(!home.path().join("xdg").exists());
}

#[test]
fn clearing_scope_in_a_child_keeps_the_ancestor_scope_for_its_state() {
    let home = tempfile::tempdir().unwrap();
    // This test binary is the scoped parent: macOS hides the environment of
    // platform binaries such as /bin/sh, as it would an agent's shell.
    let run = |args: &str, state: Option<&Path>| {
        let mut parent = support::isolated(home.path(), std::env::current_exe().unwrap());
        parent
            .args([
                "--exact",
                &support::test_name(module_path!(), "unscoped_child"),
            ])
            .args(["--ignored", "--nocapture"])
            .env("XDG_CONFIG_HOME", home.path().join("xdg"))
            .env("SHOAL_SCOPE_TOKEN", "test-scope")
            .env("CHILD_ARGS", args);
        if let Some(state) = state {
            parent.env("CHILD_STATE_DIR", state);
        }
        parent.output().unwrap()
    };
    let config = "config set agents.default codex";
    for (args, refusal) in [
        (config, "without its scope"),
        ("send s1/t1 yes", "only with their scope token"),
        ("start . --branch child", "only with their scope token"),
        ("queue start s1", "only with their scope token"),
        ("queue cancel s1", "only with their scope token"),
        ("rpc", "without its scope"),
    ] {
        let output = run(args, None);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(refusal),
            "{}",
            printed(&output)
        );
    }
    assert!(!home.path().join("xdg").exists());
    let output = run(config, Some(&home.path().join("other-state")));
    assert!(output.status.success(), "{}", printed(&output));
}

#[test]
#[ignore = "helper launched by clearing_scope_in_a_child_keeps_the_ancestor_scope_for_its_state"]
fn unscoped_child() {
    let mut command = Command::new(support::shoal_binary());
    command
        .args(std::env::var("CHILD_ARGS").unwrap().split_whitespace())
        .env_remove("SHOAL_SCOPE_TOKEN");
    if let Some(state) = std::env::var_os("CHILD_STATE_DIR") {
        command.env("SHOAL_STATE_DIR", state);
    }
    std::process::exit(command.status().unwrap().code().unwrap_or(1));
}

#[test]
fn install_works_offline_and_backs_up_the_existing_config() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("xdg/shoal/config.toml");
    let backup = config.with_extension("toml.backup");
    let template = include_str!("../../crates/shoal-core/configs/default.toml");
    for previous in [None, Some("invalid TOML ["), Some("# another edit\n")] {
        if let Some(previous) = previous {
            fs::write(&config, previous).unwrap();
        }
        let output = command(home.path())
            .args(["--json", "config", "install", "default"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["name"], "default");
        assert_eq!(result["config"], config.to_str().unwrap());
        if let Some(previous) = previous {
            assert_eq!(result["backup"], backup.to_str().unwrap());
            assert_eq!(fs::read_to_string(&backup).unwrap(), previous);
        } else {
            assert!(result["backup"].is_null());
            assert!(!backup.exists());
        }
        assert_eq!(fs::read_to_string(&config).unwrap(), template);
    }
    assert!(!home.path().join("state").exists());
}

#[test]
fn unknown_names_and_scoped_calls_leave_config_and_backup_untouched() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("xdg/shoal/config.toml");
    let backup = config.with_extension("toml.backup");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&config, "keep config").unwrap();
    fs::write(&backup, "keep backup").unwrap();
    for name in ["missing", "../default", "/tmp/default", "default.toml"] {
        let output = command(home.path())
            .args(["config", "install", name])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("default"),
            "{}",
            printed(&output)
        );
    }
    let output = command(home.path())
        .args(["config", "install", "default"])
        .env("SHOAL_SCOPE_TOKEN", "test-scope")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(config).unwrap(), "keep config");
    assert_eq!(fs::read_to_string(backup).unwrap(), "keep backup");
    assert!(!home.path().join("state").exists());
}

#[test]
fn install_picks_an_omitted_packaged_config() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("xdg/shoal/config.toml");
    let missing = command(home.path())
        .args(["config", "install"])
        .output()
        .unwrap();
    assert!(!missing.status.success(), "{}", printed(&missing));
    let fzf = home.path().join("bin/fzf");
    support::install_test_script(
        &fzf,
        "#!/bin/sh\ncat > \"$HOME/rows\"\nhead -n 1 \"$HOME/rows\"\n",
    );
    let (_master, slave) = pty::open();
    let output = command(home.path())
        .args(["config", "install"])
        .stdin(slave.try_clone().unwrap())
        .stderr(slave)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let rows = fs::read_to_string(home.path().join("rows")).unwrap();
    assert!(rows.contains("default\tdefault"), "{rows:?}");
    assert!(config.exists());
}

#[test]
fn install_preserves_symlink_targets_and_refuses_directories() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("xdg/shoal/config.toml");
    let original = home.path().join("personal.toml");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&original, "personal config").unwrap();
    std::os::unix::fs::symlink(&original, &config).unwrap();
    let run = || {
        command(home.path())
            .args(["config", "install", "default"])
            .output()
            .unwrap()
    };
    assert!(run().status.success());
    assert_eq!(fs::read_to_string(&original).unwrap(), "personal config");
    assert_eq!(
        fs::read_link(config.with_extension("toml.backup")).unwrap(),
        original
    );
    assert!(!config.is_symlink());
    assert!(run().status.success());
    assert_eq!(fs::read_to_string(&original).unwrap(), "personal config");
    assert!(!config.with_extension("toml.backup").is_symlink());
    let backup = fs::read_to_string(config.with_extension("toml.backup")).unwrap();
    fs::remove_file(&config).unwrap();
    fs::create_dir(&config).unwrap();
    fs::write(config.join("keep"), "keep").unwrap();
    assert!(!run().status.success());
    assert_eq!(fs::read_to_string(config.join("keep")).unwrap(), "keep");
    assert_eq!(
        fs::read_to_string(config.with_extension("toml.backup")).unwrap(),
        backup
    );
}

#[test]
fn checkout_profile_labels_use_the_repository_layer_and_leave_global_settings_alone() {
    use support::fixture::{Base, home};
    let base = Base::start(
        home(),
        "agents.profiles.codex.labels = ['review']",
        "app",
        &[],
    );
    base.ok(&[
        "config",
        "set",
        "--repo",
        base.repo.to_str().unwrap(),
        "agents.profiles.codex.effort",
        "high",
    ]);
    let here = |args: &[&str]| base.ok_from(base.command().current_dir(&base.repo), args);
    let view = ["view", "profile.codex/labels"];
    here(&[
        "set",
        "profile.codex",
        "--add-label",
        "review",
        "--add-label",
        "local-only",
    ]);
    let report = here(&view);
    let labels = &report["entities"][0]["labels"];
    assert_eq!(
        labels["local-only"][0]["config"], "local_config",
        "{report}"
    );
    assert_eq!(labels["review"].as_array().unwrap().len(), 2, "{report}");
    let outside = base.ok_from(base.command().current_dir(base.root.path()), &view);
    assert!(
        outside["entities"][0]["labels"]["local-only"].is_null(),
        "{outside}"
    );
    let removed = here(&["set", "profile.codex", "--remove-label", "review"]);
    assert_eq!(
        removed["entities"][0]["labels"]["review"],
        serde_json::json!([{"config":"global_config"}]),
        "{removed}"
    );
}

#[test]
fn current_label_selectors_follow_the_worktree_checkout_and_standalone_machine() {
    use support::fixture::{Base, home};
    let base = Base::start(home(), "", "app", &[]);
    base.started(&[
        base.repo.to_str().unwrap(),
        "--branch",
        "topic",
        "--label",
        "ios",
    ]);
    let status = base.space("topic");
    let worktree = Path::new(status["path"].as_str().unwrap());
    let view = |directory: &Path, path: &str| {
        base.ok_from(base.command().current_dir(directory), &["view", path])
    };
    let space = view(worktree, "s./labels");
    assert_eq!(
        space["entities"][0]["labels"]["ios"],
        serde_json::json!(["record"]),
        "{space}"
    );
    assert_eq!(view(worktree, "./labels"), space);
    assert_eq!(view(worktree, "r./s:ios/labels"), space);
    let repo = view(&base.repo, "r./labels");
    assert_eq!(repo["entities"][0]["selector"], "r1", "{repo}");
    assert_eq!(view(&base.repo, "./labels"), repo);
    let machine = view(worktree, "m./labels");
    assert_eq!(machine["entities"][0]["selector"], "m.", "{machine}");
    assert_eq!(view(base.root.path(), "./labels"), machine);
    let named = view(worktree, "m/name");
    assert_eq!(named["total"], 1, "{named}");
    assert_eq!(named["views"][0]["selector"], "m.", "{named}");
    assert!(
        !named["views"][0]["fields"][0]["value"].is_null(),
        "{named}"
    );
}

#[test]
fn a_machine_in_no_network_has_no_number_for_its_machine_flags() {
    use support::fixture::{Base, home};
    let base = Base::start(home(), "", "app", &[]);
    let named = base.ok(&["view", "m./name"]);
    let name = named["views"][0]["fields"][0]["value"]["value"].as_str();
    let name = name.unwrap_or_else(|| panic!("{named}")).to_owned();
    base.ok(&["list", "--machine", &name]);
    let refused = base.run(&["list", "--machine", "m1"]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let refused = printed(&refused).to_string();
    assert!(
        refused.contains("machines have numbers only in a network"),
        "{refused}"
    );
    let mut checkout = base.command();
    checkout.current_dir(&base.repo);
    base.ok_from(&mut checkout, &["repo", "rm", "--machine", &name, "--yes"]);
}
