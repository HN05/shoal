use super::*;

/// Fails in the worktree whose directory `$HOME/fail-setup` names.
const SETUP: &str = "#!/bin/sh\nprintf ran > .setup-ran\n\
    test \"$(cat \"$HOME/fail-setup\" 2>/dev/null)\" != \"$(basename \"$PWD\")\"\n";

fn share_worktree(fixture: &Fixture, worker: &Value, holder: &str) {
    let listed = fixture.ok(&["worktree", "ls"]);
    let number = (listed.as_array().unwrap().iter())
        .find(|listed| listed["worktree"]["path"] == worker["path"])
        .map(|listed| listed["worktree"]["number"].clone())
        .unwrap_or_else(|| panic!("{listed}"));
    let worktree = format!("w{number}");
    fixture.ok(&["worktree", "write", &worktree, "-s", holder]);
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
