use super::*;

/// Fails in the worktree whose directory `$HOME/fail-setup` names.
const SETUP: &str = "#!/bin/sh\nprintf ran > .setup-ran\n\
    test \"$(cat \"$HOME/fail-setup\" 2>/dev/null)\" != \"$(basename \"$PWD\")\"\n";

fn share_worktree(fixture: &Fixture, worker: &Value, holder: &str) {
    give_worktree(fixture, worker, "write", holder);
}

/// Gives `space` `access` to the worktree of `worker`, whose selector it
/// returns.
fn give_worktree(fixture: &Fixture, worker: &Value, access: &str, space: &str) -> String {
    let listed = fixture.ok(&["worktree", "ls"]);
    let number = (listed.as_array().unwrap().iter())
        .find(|listed| listed["worktree"]["path"] == worker["path"])
        .map(|listed| listed["worktree"]["number"].clone())
        .unwrap_or_else(|| panic!("{listed}"));
    let worktree = format!("w{number}");
    fixture.ok(&["worktree", access, &worktree, "-s", space]);
    worktree
}

/// A worker's worktree that a second space holds, after both went: its
/// path and the holder's ID.
fn held_worktree_gone_with_its_holder(fixture: &Fixture) -> (PathBuf, String) {
    install_test_script(fixture.repo.join("setup.sh"), SETUP);
    fs::write(fixture.repo.join(".gitignore"), ".setup-ran\n").unwrap();
    commit_resource_config(&fixture.repo, "setup.command = 'setup.sh'\n");
    let repo = fixture.repo.to_str().unwrap();
    let worker = fixture.started(&[repo, "--branch", "work"]);
    let holder = fixture.started(&[repo, "--branch", "holder"]);
    let path = PathBuf::from(worker["path"].as_str().unwrap());
    let holder = holder["id"].as_str().unwrap().to_owned();
    share_worktree(fixture, &worker, &holder);
    fs::remove_file(path.join(".setup-ran")).unwrap();
    fixture.ok(&["rm", "--wait", worker["id"].as_str().unwrap(), "--yes"]);
    assert!(path.exists(), "the holder keeps {}", path.display());
    fixture.ok(&["rm", "--wait", &holder, "--yes"]);
    assert!(!path.exists(), "the last holder took {}", path.display());
    (path, holder)
}

#[test]
fn restoring_the_last_holder_runs_setup_in_the_worktree_it_held() {
    let fixture = Fixture::new();
    let (path, holder) = held_worktree_gone_with_its_holder(&fixture);
    let restored = fixture.ok(&["restore", &holder]);
    assert_eq!(restored["reopened"][0]["space"]["id"], holder, "{restored}");
    assert_eq!(fs::read_to_string(path.join(".setup-ran")).unwrap(), "ran");
}

#[test]
fn a_holder_whose_held_worktree_fails_setup_comes_back_with_a_warning() {
    let fixture = Fixture::new();
    let (path, holder) = held_worktree_gone_with_its_holder(&fixture);
    let directory = path.file_name().unwrap().to_str().unwrap();
    fs::write(fixture.root.path().join("fail-setup"), directory).unwrap();
    let output = fixture.run(&["--json", "restore", &holder]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("a worktree it held is not set up"),
        "{stderr}"
    );
    assert!(path.exists(), "{}", path.display());
}

#[test]
fn a_held_worktree_is_ready_after_a_restart_cuts_its_workers_removal_short() {
    let mut fixture = Fixture::new();
    install_hook_script(
        fixture.repo.join("permit.sh"),
        r#"set -eu
touch "$HOME/hook-entered"
while test ! -f "$HOME/hook-continue"; do sleep 0.05; done
"#,
    );
    commit_resource_config(
        &fixture.repo,
        "hooks.pre_resource_release = 'permit.sh'\n[resources.signing]\n",
    );
    let worker = fixture.add("worker");
    fixture.add("holder");
    let (id, holder) = (fixture.id("worker"), fixture.id("holder"));
    share_worktree(&fixture, &worker, &holder);
    fixture.ok(&["acquire", "resource", "signing", "--space", &id]);

    fixture.ok(&["rm", &id, "--yes"]);
    wait_until("the release hook of the worker's removal", || {
        fixture.root.path().join("hook-entered").exists()
    });
    assert_eq!(fixture.space(&id)["state"], "stopping");
    fixture.restart();

    let space = fixture.space(&id);
    assert_eq!(space["state"], "ready", "{space}");
    assert!(space["error"].is_null(), "{space}");
    fs::write(fixture.root.path().join("hook-continue"), "").unwrap();
}

#[test]
fn the_user_s_new_worktree_is_set_up_and_names_its_retry_when_that_fails() {
    let fixture = Fixture::new();
    install_test_script(fixture.repo.join("setup.sh"), SETUP);
    let hook = "#!/bin/sh\nprintf ran > .hook-ran\n";
    install_test_script(fixture.repo.join("hook.sh"), hook);
    fs::write(fixture.repo.join(".gitignore"), ".setup-ran\n.hook-ran\n").unwrap();
    commit_resource_config(
        &fixture.repo,
        "setup.command = 'setup.sh'\nhooks.post_setup = 'hook.sh'\n",
    );

    let repo = fixture.repo.to_str().unwrap();
    let added = fixture.ok(&["worktree", "add", "fix-login", "--repo", repo]);

    let path = PathBuf::from(added["path"].as_str().unwrap());
    assert_eq!(fs::read_to_string(path.join(".setup-ran")).unwrap(), "ran");
    assert_eq!(fs::read_to_string(path.join(".hook-ran")).unwrap(), "ran");
    let directory = path.file_name().unwrap().to_str().unwrap();
    fs::write(fixture.root.path().join("fail-setup"), directory).unwrap();
    let listed = fixture.ok(&["worktree", "ls"]);
    let number = (listed.as_array().unwrap().iter())
        .find(|listed| listed["worktree"]["path"] == added["path"])
        .map(|listed| listed["worktree"]["number"].clone())
        .unwrap_or_else(|| panic!("{listed}"));
    let failed = fixture.run(&["--json", "setup", &format!("w{number}")]);
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains(&format!("the setup of worktree w{number} failed")),
        "{stderr}"
    );
}

#[test]
fn the_user_s_editor_opens_a_picked_worktree_they_hold() {
    let fixture = Fixture::new();
    let repo = fixture.repo.to_str().unwrap();
    let held = fixture.ok(&["worktree", "add", "held", "--repo", repo]);
    let root = fixture.root.path();
    install_test_script(root.join("bin/fzf"), "#!/bin/sh\nhead -n 1\n");
    let editor = root.join("editor");
    let script =
        "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$TMPDIR\" \"$@\" > \"$HOME/edited\"\nexit 7\n";
    install_test_script(&editor, script);
    let mut edit = fixture.command();
    edit.env_remove("VISUAL")
        .env("EDITOR", &editor)
        .env("TMPDIR", root)
        .args(["edit", "--", "--flag"]);

    let (output, transcript) = fixture.interactive_command(edit.current_dir(root), "");

    assert_eq!(output.status.code(), Some(7), "{transcript}");
    let path = held["path"].as_str().unwrap();
    assert_eq!(
        fs::read_to_string(root.join("edited")).unwrap(),
        format!("{path}\n{}\n{path}\n--flag\n", root.display())
    );
}

#[test]
fn the_user_s_picked_worktree_opens_in_the_repository_s_edit_command_and_environment() {
    let fixture = Fixture::new();
    commit_resource_config(
        &fixture.repo,
        "[commands]\nedit = ['sh', '-c', 'echo \"$GREETING $1 $PWD\" > \"$HOME/edited\"', 'edit', '{branch}']\n\
         [env]\nGREETING = 'hello'\n",
    );
    let repo = fixture.repo.to_str().unwrap();
    let held = fixture.ok(&["worktree", "add", "held", "--repo", repo]);

    let (output, rows) = fixture.pick(&["edit"], "0", "");

    assert!(output.status.success(), "{}\n{rows}", printed(&output));
    assert_eq!(
        fs::read_to_string(fixture.root.path().join("edited")).unwrap(),
        format!("hello held {}\n", held["path"].as_str().unwrap())
    );
}

#[test]
fn the_user_s_editor_finds_the_tools_a_build_preset_adds_first() {
    let fixture = Fixture::new();
    commit_resource_config(
        &fixture.repo,
        "[commands]\nedit = ['sh', '-c', 'printf %s \"${PATH%%:*}|$SHOAL_PATH_PREFIX\" > \"$HOME/edited\"']\n\
         [setup]\npresets = ['xcode']\n",
    );
    let repo = fixture.repo.to_str().unwrap();
    fixture.ok(&["worktree", "add", "held", "--repo", repo, "--skip-setup"]);

    let (output, rows) = fixture.pick(&["edit"], "0", "");

    assert!(output.status.success(), "{}\n{rows}", printed(&output));
    let edited = fs::read_to_string(fixture.root.path().join("edited")).unwrap();
    let (first, prefix) = edited.split_once('|').unwrap();
    assert!(
        first.contains("preset.xcode-files") && first.ends_with("/bin"),
        "{edited}"
    );
    assert_eq!(prefix, "");
}

#[test]
fn edit_inside_a_worktree_the_user_holds_opens_that_worktree() {
    let fixture = Fixture::new();
    let repo = fixture.repo.to_str().unwrap();
    fixture.ok(&["worktree", "add", "other", "--repo", repo]);
    let held = fixture.ok(&["worktree", "add", "held", "--repo", repo]);
    let path = held["path"].as_str().unwrap();
    let inside = Path::new(path).join("inside");
    fs::create_dir(&inside).unwrap();

    let output = (fixture.command())
        .env_remove("VISUAL")
        .env("EDITOR", "printf %s")
        .current_dir(&inside)
        .arg("edit")
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(String::from_utf8_lossy(&output.stdout), path);
}

/// A chat's ID, and a worker started after it.
fn chat_and_worker(fixture: &Fixture) -> (String, Value) {
    let repo = fixture.repo.to_str().unwrap();
    let repository = fixture.ok(&["repo", "add", repo]);
    fixture.chat_at(&repository, "talk", Value::Null);
    let worker = fixture.started(&[repo, "--branch", "work"]);
    (fixture.id("talk"), worker)
}

#[test]
fn edit_opens_a_worktree_that_only_a_chat_holds() {
    let fixture = Fixture::new();
    commit_resource_config(
        &fixture.repo,
        "[commands]\nedit = ['sh', '-c', 'echo \"$GREETING $1 $PWD\" > \"$HOME/edited\"', 'edit', '{branch}']\n\
         [env]\nGREETING = 'hello'\n",
    );
    let (chat, worker) = chat_and_worker(&fixture);
    let worktree = give_worktree(&fixture, &worker, "write", &chat);
    fixture.ok(&["rm", "--wait", worker["id"].as_str().unwrap(), "--yes"]);
    let edited = fixture.root.path().join("edited");
    let opened = format!("hello work {}\n", worker["path"].as_str().unwrap());

    let (output, rows) = fixture.pick(&["edit"], "0", "");

    assert!(output.status.success(), "{}\n{rows}", printed(&output));
    assert_eq!(rows.lines().count(), 1, "{rows}");
    assert_eq!(fs::read_to_string(&edited).unwrap(), opened);

    fs::remove_file(&edited).unwrap();
    let named = fixture.run(&["edit", &worktree]);

    assert!(named.status.success(), "{}", printed(&named));
    assert_eq!(fs::read_to_string(&edited).unwrap(), opened);
}

#[test]
fn edit_opens_a_worktree_through_a_chat_that_only_reads_it() {
    let fixture = Fixture::new();
    commit_resource_config(
        &fixture.repo,
        "[commands]\nedit = ['sh', '-c', 'pwd > \"$HOME/edited\"']\n",
    );
    let (chat, worker) = chat_and_worker(&fixture);
    give_worktree(&fixture, &worker, "read", &chat);

    let (output, rows) = fixture.pick(&["edit"], "0", "");

    assert!(output.status.success(), "{}\n{rows}", printed(&output));
    assert!(rows.lines().next().unwrap().contains("talk"), "{rows}");
    assert_eq!(
        fs::read_to_string(fixture.root.path().join("edited")).unwrap(),
        format!("{}\n", worker["path"].as_str().unwrap())
    );
}
