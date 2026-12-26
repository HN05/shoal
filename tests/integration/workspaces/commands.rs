use super::*;

#[test]
fn configured_commands_preserve_arguments_scope_and_exit_status() {
    let fixture = Fixture::with_config(Some(
        "[commands]\ncheck = ['sh', '-c', 'cat; printf \"%s\\n\" \"$SHOAL_WORKSPACE\" \"$@\"; test -n \"$SHOAL_SCOPE_TOKEN\" || exit 99; exit 7', 'check', 'literal $HOME']\n",
    ));
    let workspace = fixture.started(&[fixture.repo.to_str().unwrap(), "--branch", "custom"]);
    let path = workspace["path"].as_str().unwrap();
    let mut child = fixture
        .command()
        .current_dir(path)
        .args(["run", "check", "-w", ".", "--", "two words", "--flag"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"pipe:").unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(7),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        b"pipe:custom\nliteral $HOME\ntwo words\n--flag\n"
    );
    assert_eq!(
        fixture.section(&fixture.id("custom"), "usage")["executions"],
        serde_json::json!([])
    );
    fs::write(
        Path::new(path).join(".shoal.toml"),
        "[commands]\ncheck = ['printf', '%s', 'from worktree']\n",
    )
    .unwrap();
    assert_eq!(
        fixture
            .run(&["run", "check", "-w", &fixture.id("custom")])
            .stdout,
        b"from worktree"
    );
    let saved = fixture.root.path().join("commands.toml");
    fs::write(&saved, "[commands]\ncheck = ['printf', '%s', 'saved']\n").unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &saved);
    assert_eq!(
        fixture
            .run(&["run", "check", "-w", &fixture.id("custom")])
            .stdout,
        b"saved"
    );
}

#[test]
fn edit_runs_the_editor_or_the_configured_edit_command() {
    let fixture = Fixture::new();
    let workspace = fixture.add("editing");
    let path = workspace["path"].as_str().unwrap();
    let edit = |visual: Option<&str>, editor: Option<&str>| {
        let mut command = fixture.command();
        for (name, value) in [("VISUAL", visual), ("EDITOR", editor)] {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        command
            .args(["edit", &fixture.id("editing"), "--", "--flag"])
            .output()
            .unwrap()
    };
    let output = edit(Some("printf %s|"), Some("false"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{path}|--flag|")
    );
    assert_eq!(
        edit(None, Some("printf %s|")).stdout,
        format!("{path}|--flag|").as_bytes()
    );
    let output = edit(None, None);
    assert!(!output.status.success());

    fs::write(
        Path::new(path).join(".shoal.toml"),
        "[commands]\nedit = ['printf', '%s|', '{branch}']\n",
    )
    .unwrap();
    assert_eq!(edit(Some("false"), None).stdout, b"editing|--flag|");
}

#[test]
fn run_lists_command_layers_and_executes_names_that_collide_with_built_ins() {
    let fixture = Fixture::with_config(Some(
        "[commands]\nglobal = ['printf', '%s', 'global command']\nshadowed = ['global']\nlist = ['printf', '%s', 'configured list']\n[agents.profiles.claude]\ncommand = ['global-claude']\n",
    ));
    let workspace = fixture.add("run-command");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(
        path.join(".shoal.toml"),
        "[commands]\nshadowed = ['worktree']\nworktree = ['worktree-only']\n",
    )
    .unwrap();
    let saved = fixture.root.path().join("run-commands.toml");
    fs::write(
        &saved,
        "[commands]\nshadowed = ['saved']\nsaved = ['saved-only']\n",
    )
    .unwrap();
    fixture.save_local_config(fixture.repo.to_str().unwrap(), &saved);

    let output = fixture.run(&["run", "list", "--workspace", &fixture.id("run-command")]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"configured list");
    assert!(fixture.ok(&["list"]).is_array());

    let output = fixture
        .command()
        .current_dir(path)
        .args(["--json", "run", "-w", "."])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let listed: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    let command = |name: &str| listed.iter().find(|entry| entry["name"] == name).unwrap();
    assert!(!listed.iter().any(|entry| entry["name"] == "claude"));
    assert_eq!(command("global")["layer"], "global_config");
    assert_eq!(command("worktree")["layer"], "worktree_file");
    assert_eq!(command("saved")["layer"], "local_config");
    assert_eq!(command("shadowed")["argv"], serde_json::json!(["saved"]));
    assert_eq!(command("shadowed")["layer"], "local_config");

    let other = fixture.add("other-commands");
    let other_path = Path::new(other["path"].as_str().unwrap());
    fs::write(
        other_path.join(".shoal.toml"),
        "[commands]\nother = ['other-worktree-only']\n",
    )
    .unwrap();
    let output = fixture
        .command()
        .current_dir(path)
        .args([
            "--json",
            "run",
            "--workspace",
            &fixture.id("other-commands"),
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let listed: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert!(listed.iter().any(|entry| entry["name"] == "other"));
    assert!(!listed.iter().any(|entry| entry["name"] == "worktree"));
    assert!(
        !fixture
            .run(&["run", "--workspace", &fixture.id("missing-workspace")])
            .status
            .success()
    );
}

#[test]
fn repository_commands_pick_a_workspace_that_defines_them() {
    let fixture = Fixture::new();
    let defining = fixture.add("defining");
    fixture.add("other");
    let path = Path::new(defining["path"].as_str().unwrap());
    fs::write(
        path.join(".shoal.toml"),
        "[commands]\nlocal-check = ['printf', '%s', 'repository command']\n",
    )
    .unwrap();
    let id = defining["id"].as_str().unwrap();
    let (output, rows) = fixture.pick(&["run", "local-check"], id, "");
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(output.stdout, b"repository command");
    assert!(rows.starts_with(&format!("{id}\t")), "{rows:?}");
    assert_eq!(rows.lines().count(), 1, "{rows:?}");
    let previous = fixture.run(&["run", "local-check", "-w", "-"]);
    assert!(previous.status.success(), "{}", printed(&previous));
    assert_eq!(previous.stdout, b"repository command");
    let (output, rows) = fixture.pick(&["run", "lsit"], id, "");
    assert!(!output.status.success());
    assert!(rows.is_empty(), "{rows:?}");
}

fn failure_message(output: &Output, json: bool) -> String {
    if !json {
        return String::from_utf8_lossy(&output.stderr).into_owned();
    }
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    error["error"]["message"].as_str().unwrap().to_owned()
}

#[test]
fn undefined_commands_fail_as_unknown_in_every_form() {
    let fixture = Fixture::new();
    let workspace = fixture.add("command-target");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(
        path.join(".shoal.toml"),
        "[commands]\nlocal-check = ['printf', '%s', 'repository command']\n",
    )
    .unwrap();
    let (output, transcript) = fixture.interactive_command(
        fixture.command().current_dir(path).args(["run", "bogus"]),
        "n\n",
    );
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(
        transcript.contains("unknown command") && !transcript.contains("[y/N]"),
        "{transcript}"
    );
    for directory in [fixture.root.path(), path] {
        for (format, json) in [("--text", false), ("--json", true)] {
            for args in [
                vec!["run", "bogus"],
                vec!["run", "bogus", "--", "x"],
                vec!["run", "bogus", "--workspace", &fixture.id("command-target")],
            ] {
                let output = fixture
                    .command()
                    .current_dir(directory)
                    .arg(format)
                    .args(&args)
                    .output()
                    .unwrap();
                assert!(!output.status.success(), "{directory:?} {args:?}");
                assert!(output.stdout.is_empty(), "{args:?}: {}", printed(&output));
                let error = failure_message(&output, json);
                assert!(error.contains("unknown command \"bogus\""), "{error}");
                assert!(!error.contains("workspace"), "{args:?}: {error}");
            }
        }
    }
    let output = fixture.run(&[
        "run",
        "local-check",
        "-w",
        &fixture.id("command-target"),
        "--",
        "extra",
    ]);
    assert_eq!(
        output.stdout,
        b"repository commandextra",
        "{}",
        printed(&output)
    );
}

#[test]
fn a_top_level_name_runs_no_configured_command_or_agent() {
    let fixture = Fixture::with_config(Some(
        "[commands]
check = ['printf', '%s', 'ran']
",
    ));
    let workspace = fixture.add("command-target");
    let path = Path::new(workspace["path"].as_str().unwrap());
    for args in [
        vec!["check"],
        vec!["check", &fixture.id("command-target")],
        vec!["claude", &fixture.id("command-target")],
        vec!["bogus", "--", "x"],
    ] {
        let output = fixture
            .command()
            .current_dir(path)
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}: {}",
            printed(&output)
        );
        assert!(output.stdout.is_empty(), "{args:?}: {}", printed(&output));
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(&format!("'{}'", args[0])), "{error}");
        assert!(error.contains("`shoal run <name>`"), "{error}");
    }
}

#[test]
fn misspelled_built_ins_are_rejected_with_a_suggestion() {
    let fixture = Fixture::new();
    let workspace = fixture.add("command-target");
    let path = Path::new(workspace["path"].as_str().unwrap());
    for directory in [fixture.root.path(), path] {
        for args in [vec!["lease"], vec!["lease", &fixture.id("command-target")]] {
            let output = fixture
                .command()
                .current_dir(directory)
                .args(&args)
                .output()
                .unwrap();
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{directory:?} {args:?}");
            assert!(error.contains("'leases'"), "{error}");
        }
    }
    fs::write(
        path.join(".shoal.toml"),
        "[commands]\nports = ['printf', '%s', 'configured command']\n",
    )
    .unwrap();
    let output = fixture.run(&["run", "ports", "-w", &fixture.id("command-target")]);
    assert!(output.status.success());
    assert_eq!(output.stdout, b"configured command");
}

#[test]
fn a_space_s_process_changes_no_hub_membership_after_clearing_its_token() {
    let fixture = Fixture::new();
    fixture.add("work");
    let output = fixture
        .command()
        .args(["run", "--workspace", &fixture.id("work"), "--", "sh", "-c"])
        .arg(r#"env -u SHOAL_SCOPE_TOKEN "$0" network pair; exit $?"#)
        .arg(support::shoal_binary())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", printed(&output));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("user's own terminal"),
        "{}",
        printed(&output)
    );
}

#[test]
fn users_and_parent_processes_run_and_diff_in_the_child_after_cd() {
    let fixture = Fixture::new();
    let parent = fixture.add("parent");
    let id = parent["id"].as_str().unwrap();
    let child = fixture.started(&["--parent", id, "--branch", "child"]);
    let parent_path = Path::new(parent["path"].as_str().unwrap());
    let child_path = Path::new(child["path"].as_str().unwrap());
    let api = child_path.join("crates/api");
    fs::create_dir_all(&api).unwrap();
    for (root, name) in [(parent_path, "parent"), (child_path, "child")] {
        fs::write(root.join("tracked"), format!("{name} change\n")).unwrap();
        fs::write(
            root.join(".shoal.toml"),
            format!(
                "[commands]\n{name}-only = ['pwd']\nwhere = ['sh', '-c', 'echo {name}; pwd']\n"
            ),
        )
        .unwrap();
    }
    let invoke = |scoped: bool, args: &[&str]| {
        let mut command = fixture.command();
        if scoped {
            command
                .args([
                    "run",
                    "-w",
                    id,
                    "--",
                    "sh",
                    "-c",
                    r#"cd "$1" && shift && exec "$@""#,
                    "parent",
                ])
                .arg(&api)
                .arg(support::shoal_binary());
        } else {
            command.current_dir(&api);
        }
        command.arg("--json").args(args).output().unwrap()
    };
    for scoped in [false, true] {
        let run = |args: &[&str]| {
            let output = invoke(scoped, args);
            assert!(output.status.success(), "{args:?}: {}", printed(&output));
            String::from_utf8(output.stdout).unwrap()
        };
        assert_eq!(run(&["run", "--", "pwd"]).trim(), api.to_str().unwrap());
        assert_eq!(
            run(&["run", "where"]),
            format!("child\n{}\n", child_path.display())
        );
        assert_eq!(
            run(&["run", "-w", id, "--", "pwd"]).trim(),
            parent_path.to_str().unwrap()
        );
        assert_eq!(
            run(&["run", "-w", child["id"].as_str().unwrap(), "--", "pwd"]).trim(),
            api.to_str().unwrap()
        );
        let listing = run(&["run"]);
        assert!(
            listing.contains("child-only") && !listing.contains("parent-only"),
            "{listing}"
        );
        let diff = run(&["diff"]);
        assert!(
            diff.contains("+child change") && !diff.contains("+parent change"),
            "{diff}"
        );
        let missing = invoke(scoped, &["run", "parent-only"]);
        assert!(!missing.status.success(), "{}", printed(&missing));
        if scoped {
            let status: Value = serde_json::from_str(&run(&["status"])).unwrap();
            let selector = format!("s{}", parent["number"]);
            assert_eq!(
                status["lines"][0]["selector"],
                selector.as_str(),
                "{status}"
            );
            assert_eq!(
                run(&["run", "-w", ".", "--", "pwd"]).trim(),
                parent_path.to_str().unwrap()
            );
            run(&["branch", "rename", "renamed-child"]);
        }
    }
    assert_eq!(
        git(child_path, &["branch", "--show-current"]).trim(),
        "renamed-child"
    );
    assert_eq!(
        git(parent_path, &["branch", "--show-current"]).trim(),
        "parent"
    );
}

#[test]
fn changing_an_inferred_worktree_requires_terminal_confirmation() {
    let fixture = Fixture::new();
    let workspace = fixture.add("confirmation");
    let root = Path::new(workspace["path"].as_str().unwrap());
    fixture.ok(&["checkpoint", workspace["id"].as_str().unwrap()]);
    let long_name = "x".repeat(201);
    for (args, error) in [
        (&["branch", "rename", "bad..name"][..], "valid Git branch"),
        (&["branch", "create", "bad..name"], "valid Git branch"),
        (&["branch", "rename", "HEAD"], "ambiguous"),
        (
            &["branch", "base", "set", "s999999"],
            "no workspace or branch",
        ),
        (&["branch", "base", "clear"], "already builds on that base"),
        (&["restore", "--checkpoint", "999999"], "no checkpoint"),
        (&["checkpoint", "--name", &long_name], "at most"),
        (&["merge", "--auto"], "applies to a PR merge"),
    ] {
        let (output, text) =
            fixture.interactive_command(fixture.command().current_dir(root).args(args), "n\n");
        assert!(
            !output.status.success() && text.contains(error) && !text.contains("[y/N]"),
            "{args:?}: {text}"
        );
    }
    let expected = format!("workspace s{}", workspace["number"]);
    for args in [
        &["run", "--", "true"][..],
        &["edit"],
        &["setup"],
        &["refresh"],
        &["branch", "create", "new"],
        &["branch", "rename", "renamed"],
        &["checkpoint"],
        &["restore", "--checkpoint", "1"],
        &["pr", "open"],
        &["merge"],
        &["unmerge"],
    ] {
        let (output, text) =
            fixture.interactive_command(fixture.command().current_dir(root).args(args), "n\n");
        assert!(
            !output.status.success() && text.contains(&expected) && text.contains("cancelled"),
            "{args:?}: {text}"
        );
    }
    for args in [&["branch", "base"][..], &["conflicts"], &["diff"]] {
        let output = fixture
            .command()
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
    }
}

fn install_scope_launcher(fixture: &Fixture) {
    install_test_script(
        fixture.root.path().join("bin/systemd-run"),
        r##"#!/bin/sh
while [ "$#" -gt 0 ]; do
    case "$1" in
        --version) echo 'systemd 254'; exit ;;
        --slice=*) slice=${1#--slice=} ;;
        --unit=*) unit=${1#--unit=} ;;
        --) shift; break ;;
    esac
    shift
done
export TEST_SCOPE="$slice/$unit"
exec "$@"
"##,
    );
}

#[test]
fn detached_setup_gets_its_own_work_scope_while_nested_runs_share_one() {
    let fixture = Fixture::new();
    install_scope_launcher(&fixture);
    let workspace = fixture.add("work");
    let path = Path::new(workspace["path"].as_str().unwrap());
    install_test_script(
        path.join("setup.sh"),
        r#"#!/bin/sh
echo "$TEST_SCOPE" > setup-scope
printf %s "${SHOAL_ADMITTED_RUN+set}" > setup-admission
"#,
    );
    fs::write(path.join(".shoal.toml"), "setup.command = 'setup.sh'\n").unwrap();
    let script = r#"
        echo "$TEST_SCOPE" > outer-scope
        "$0" run -- printenv TEST_SCOPE > inner-scope
        "$0" setup
    "#;
    let output = fixture.output(
        fixture
            .command()
            .env("SHOAL_DEV_USER_FILES", "1")
            .current_dir(path)
            .args(["run", "--", "sh", "-ec", script, support::shoal_binary()]),
    );
    assert!(output.status.success(), "{}", printed(&output));
    let read = |name| fs::read_to_string(path.join(name)).unwrap();
    let outer = read("outer-scope");
    let setup = read("setup-scope");
    assert_eq!(outer, read("inner-scope"));
    assert_ne!(outer, setup);
    for group in [outer, setup] {
        assert!(group.starts_with("shoal-work-task.slice/shoal-"), "{group}");
    }
    assert_eq!(read("setup-admission"), "");
    assert_one_admission(&fixture, &fixture.id("work"));
}

fn assert_one_admission(fixture: &Fixture, space: &str) {
    let log = fixture.run(&["log", space, "--json"]);
    assert!(log.status.success(), "{}", printed(&log));
    let entries = String::from_utf8(log.stdout).unwrap();
    let runs = entries
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|entry| entry["kind"] == "command_ran");
    assert_eq!(runs.count(), 1, "{entries}");
}
