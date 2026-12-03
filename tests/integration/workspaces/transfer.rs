//! Moving workspaces: to a file, which `restore --from` opens, over SSH and
//! with `migrate`, and the agent sessions that go with them.
use super::herdr::install_fake_herdr;
use super::zmx::wait_zmx_sessions_ended;
use super::*;

#[test]
fn export_and_import_move_a_workspace_through_a_file_or_a_pipe() {
    let fixture = Fixture::with_config(Some(
        "[agents.claude]\ncommand = ['sh', './agent.sh']\nresume_command = ['sh', './resume.sh']\n",
    ));
    let workspace = fixture.add("moving");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    fs::write(path.join("notes"), "draft\n").unwrap();
    // When the agent starts again after the move, it records its arguments
    // and runs until the test releases it, or for at most two minutes.
    fs::write(
        path.join("agent.sh"),
        "if [ -e agent-started ]; then printf '%s\\n' \"$@\" > agent-args; \
         i=0; while [ ! -e release ] && [ $i -lt 120 ]; do sleep 1; i=$((i + 1)); done; \
         exit 0; fi\n\
         trap 'exit 0' TERM\ntouch agent-started\nwhile :; do sleep 1; done\n",
    )
    .unwrap();
    fs::write(path.join("resume.sh"), "touch resumed\n").unwrap();
    let agent = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("moving"),
            "--here",
            "--agent",
            "claude",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("agent started", || path.join("agent-started").exists());

    let inside = path.join("moving.shoal");
    let refused = fixture.run(&[
        "move",
        &fixture.id("moving"),
        "-o",
        inside.to_str().unwrap(),
    ]);
    assert!(!refused.status.success());
    assert!(path.exists() && !inside.exists());
    let file = fixture.root.path().join("moving.shoal");
    let file = file.to_str().unwrap();
    let exported = fixture.ok(&["move", &fixture.id("moving"), "-o", file]);
    assert!(agent.wait_with_output().unwrap().status.success());
    assert_eq!(exported["moved"][0]["manifest"]["record"]["name"], "moving");
    assert!(
        exported["moved"][0]["manifest"]["bundle"]
            .as_u64()
            .is_some()
    );
    let agents = exported["moved"][0]["manifest"]["record"]["agents"]
        .as_array()
        .unwrap();
    assert_eq!(agents.len(), 1, "{exported}");
    assert_eq!(agents[0]["record"]["moved"], true);
    assert!(!path.exists());
    // The repository has no origin to select the importing one by.
    let unselected = fixture.run(&["restore", "--from", file, "--no-resume"]);
    assert!(!unselected.status.success());

    let repo = fixture.repo.to_str().unwrap();
    let imported = fixture.ok(&["restore", "--from", file, "--repo", repo, "--no-resume"]);
    assert_eq!(imported["space"]["name"], "moving");
    assert_eq!(imported["space"]["state"], "ready");
    assert_eq!(fs::read_to_string(path.join("notes")).unwrap(), "draft\n");
    assert_eq!(
        fixture.ok(&["restore"])["removed"].clone(),
        serde_json::json!([])
    );
    // The agent never reported a session, so it starts as a new agent
    // does, told the workspace moved.
    let record = fixture
        .root
        .path()
        .join("state/workspaces")
        .join(imported["space"]["id"].as_str().unwrap())
        .join(format!(
            "{}.recovery.json",
            agents[0]["execution"].as_str().unwrap()
        ));
    assert!(record.exists());
    let resumed = fixture
        .command()
        .args(["resume", &fixture.id("moving"), "--focus"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_until("agent started again", || path.join("agent-args").exists());
    // Its wrapper consumes the moved record once the agent registers, while
    // the agent still runs.
    wait_until("moved record consumed", || !record.exists());
    fs::write(path.join("release"), "").unwrap();
    let resumed = resumed.wait_with_output().unwrap();
    assert!(resumed.status.success(), "{}", printed(&resumed));
    assert!(!path.join("resumed").exists());

    // With -, a piped move writes to standard output and a piped import
    // reads standard input. An origin that is a local path selects
    // the repository, as a URL does.
    let origin = fixture.root.path().join("origin.git");
    git(
        fixture.root.path(),
        &["init", "--quiet", "--bare", "origin.git"],
    );
    git(
        &fixture.repo,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    let exported = fixture
        .command()
        .args(["move", &fixture.id("moving"), "-o", "-"])
        .output()
        .unwrap();
    assert!(
        exported.status.success(),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let mut import = fixture
        .command()
        .args(["--json", "restore", "--from", "-", "--no-resume"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    import
        .stdin
        .take()
        .unwrap()
        .write_all(&exported.stdout)
        .unwrap();
    let imported = import.wait_with_output().unwrap();
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    let imported: Value = serde_json::from_slice(&imported.stdout).unwrap();
    assert_eq!(imported["space"]["name"], "moving");
    assert_eq!(fs::read_to_string(path.join("notes")).unwrap(), "draft\n");
}

#[test]
fn import_restore_queues_the_agents_the_export_stopped_once_post_setup_succeeds() {
    let fixture = Fixture::with_config(Some(&format!(
        "{UNLIMITED_AGENTS}[agents.claude]\ncommand = ['sh', './agent.sh']\n"
    )));
    // Once the test arms it, the post-setup hook fails; otherwise it marks
    // the workspace set up.
    let armed = fixture.root.path().join("fail-post-setup");
    install_test_script(
        fixture.repo.join("post-setup.sh"),
        format!(
            "#!/bin/sh\nif [ -e '{}' ]; then exit 3; fi\ntouch post-setup-done\n",
            armed.display()
        ),
    );
    commit_resource_config(&fixture.repo, "hooks.post_setup = 'post-setup.sh'\n");
    // Queued restores start in detached zmx sessions.
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let workspace = fixture.add("handed");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    fs::remove_file(path.join("post-setup-done")).unwrap();
    // The agent runs until it is stopped; started again, it records whether
    // post-setup ran first and runs until the test releases it, or for at
    // most two minutes.
    fs::write(
        path.join("agent.sh"),
        "if [ -e agent-started ]; then \
         if [ -e post-setup-done ]; then touch agent-restarted; else touch agent-before-setup; fi; \
         i=0; while [ ! -e release ] && [ $i -lt 120 ]; do sleep 1; i=$((i + 1)); done; \
         exit 0; fi\n\
         trap 'exit 0' TERM\ntouch agent-started\nwhile :; do sleep 1; done\n",
    )
    .unwrap();
    let agent = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("handed"),
            "--here",
            "--agent",
            "claude",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("agent started", || path.join("agent-started").exists());
    wait_registered_execution(&fixture, "handed");
    let repo = fixture.repo.to_str().unwrap();
    let export = |name: &str| {
        let file = fixture.root.path().join(name);
        fixture.ok(&["move", &fixture.id("handed"), "-o", file.to_str().unwrap()]);
        file
    };
    let file = export("first.shoal");
    assert!(agent.wait_with_output().unwrap().status.success());

    // A failed post-setup leaves the agents stopped.
    fs::write(&armed, "").unwrap();
    let failed = fixture.run(&["restore", "--from", file.to_str().unwrap(), "--repo", repo]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue"])),
        serde_json::json!([])
    );
    assert!(path.exists() && !path.join("post-setup-done").exists());

    fs::remove_file(&armed).unwrap();
    let file = export("second.shoal");
    let imported = fixture.ok(&["restore", "--from", file.to_str().unwrap(), "--repo", repo]);
    let queued = imported["queued"]["queued"].as_array().unwrap();
    assert_eq!(queued.len(), 1, "{imported}");
    wait_until("agent restarted", || {
        path.join("agent-restarted").exists() || path.join("agent-before-setup").exists()
    });
    fs::write(path.join("release"), "").unwrap();
    wait_zmx_sessions_ended(fixture.root.path());
    assert!(path.join("agent-restarted").exists());
}

/// Install an `ssh` in `fixture`'s PATH that runs the remote command in
/// `other`'s home and state, as on another machine, and refuses the host
/// `down`.
fn install_ssh_to(fixture: &Fixture, other: &Fixture) {
    let other = other.root.path().display();
    install_test_script(
        fixture.root.path().join("bin/ssh"),
        format!(
            "#!/bin/sh\n\
             while [ \"$1\" = -o ]; do shift 2; done\n\
             [ \"$1\" = -- ] && shift\n\
             if [ \"$1\" = down ]; then echo 'ssh: connect to host down: refused' >&2; exit 255; fi\n\
             shift\n\
             cd '{other}' || exit 255\n\
             export HOME='{other}' ZDOTDIR='{other}' SHOAL_STATE_DIR='{other}/state' ZMX_DIR='{other}/zmx'\n\
             export PATH='{other}/bin':\"$PATH\"\n\
             exec sh -c \"$*\"\n"
        ),
    );
}

/// Two machines with `config`, whose repositories are clones of one origin,
/// named by a URL as remotes usually are, which import matches, and where
/// `ssh mini` on the first reaches the second.
fn two_machines(config: Option<&str>) -> (Fixture, Fixture) {
    let here = Fixture::with_config(config);
    let there = Fixture::with_config(config);
    let origin = add_origin(&here);
    git(there.root.path(), &["clone", "-q", &origin, "clone"]);
    there.ok(&[
        "repo",
        "add",
        there.root.path().join("clone").to_str().unwrap(),
    ]);
    install_ssh_to(&here, &there);
    (here, there)
}

/// Give `fixture`'s repository an origin, named by a URL as remotes
/// usually are, which an import matches, and return that URL.
fn add_origin(fixture: &Fixture) -> String {
    git(
        fixture.root.path(),
        &["init", "-q", "--bare", "-b", "main", "origin.git"],
    );
    let origin = fs::canonicalize(fixture.root.path().join("origin.git")).unwrap();
    let origin = format!("file://{}", origin.display());
    git(&fixture.repo, &["remote", "add", "origin", &origin]);
    git(&fixture.repo, &["push", "-q", "-u", "origin", "HEAD:main"]);
    git(&fixture.repo, &["remote", "set-head", "origin", "main"]);
    origin
}

/// The config of machines whose agent runs `agent.sh` in its workspace.
fn agent_config() -> String {
    format!("{UNLIMITED_AGENTS}[agents.claude]\ncommand = ['sh', './agent.sh']\n")
}

/// Start the agent of a new workspace `handed` of `fixture` in the
/// terminal, returning its process and the workspace's path. The agent runs
/// until it is stopped; started again, it records that and runs until the
/// test releases it, or for at most two minutes.
fn start_handed_agent(fixture: &Fixture) -> (std::process::Child, PathBuf) {
    let workspace = fixture.add("handed");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    fs::write(
        path.join("agent.sh"),
        "if [ -e agent-started ]; then touch agent-restarted; \
         i=0; while [ ! -e release ] && [ $i -lt 120 ]; do sleep 1; i=$((i + 1)); done; \
         exit 0; fi\n\
         trap 'exit 0' TERM\ntouch agent-started\nwhile :; do sleep 1; done\n",
    )
    .unwrap();
    let agent = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("handed"),
            "--here",
            "--agent",
            "claude",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("agent started", || path.join("agent-started").exists());
    wait_registered_execution(fixture, "handed");
    (agent, path)
}

#[test]
fn move_ssh_hands_a_workspace_and_its_agent_to_another_shoal() {
    let (here, there) = two_machines(Some(&agent_config()));
    // Queued restores start in detached zmx sessions.
    install_test_script(there.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let (agent, path) = start_handed_agent(&here);

    // A machine ssh cannot reach removes nothing.
    let shoal = support::shoal_binary();
    let refused = here.run(&[
        "move",
        "--ssh",
        "down",
        &here.id("handed"),
        "--shoal",
        shoal,
    ]);
    assert!(!refused.status.success());
    assert!(path.join("agent.sh").exists());
    // Neither does a Shoal ssh's PATH cannot find there.
    let missing = here.run(&[
        "move",
        "--ssh",
        "mini",
        &here.id("handed"),
        "--shoal",
        "missing-shoal",
    ]);
    assert!(!missing.status.success());
    assert!(path.join("agent.sh").exists());

    let moved = here.ok(&[
        "move",
        "--ssh",
        "mini",
        &here.id("handed"),
        "--shoal",
        shoal,
    ]);
    assert!(agent.wait_with_output().unwrap().status.success());
    assert_eq!(moved["failed"], serde_json::json!([]), "{moved}");
    let arrived = &moved["moved"][0]["arrived"];
    assert_eq!(arrived["space"]["name"], "handed", "{moved}");
    assert_eq!(arrived["queued"].as_array().unwrap().len(), 1);
    assert!(!path.exists());
    let moved_path = Path::new(arrived["space"]["path"].as_str().unwrap()).to_owned();
    assert!(moved_path.starts_with(fs::canonicalize(there.root.path()).unwrap()));
    wait_until("agent restarted there", || {
        moved_path.join("agent-restarted").exists()
    });
    fs::write(moved_path.join("release"), "").unwrap();
    wait_zmx_sessions_ended(there.root.path());
}

#[test]
fn move_ssh_takes_the_chat_in_a_workspace_with_it() {
    let (here, there) = two_machines(Some(CHAT_AGENT_CONFIG));
    let workspace = chat_in_worktree(&here, &chat_agent(), || {
        here.ok(&["stop", &here.id("reading")]);
    });
    let chat = here.ok(&["list", "--chats"])[0].clone();

    let shoal = support::shoal_binary();
    let worker = here.id("worker");
    let args = [
        "move",
        "--ssh",
        "mini",
        &worker,
        "--shoal",
        shoal,
        "--no-resume",
        "--yes",
    ];
    let moved = here.ok(&args);
    assert_eq!(moved["failed"], serde_json::json!([]), "{moved}");
    assert_eq!(here.ok(&["list", "--chats"]), serde_json::json!([]));
    let chats = there.ok(&["list", "--chats"]);
    assert_eq!(
        (&chats[0]["id"], &chats[0]["workdir"]["workspace"]["id"]),
        (&chat["id"], &workspace["id"]),
        "{chats}"
    );
}

/// A machine `here` with `config`, whose repository has no origin, so an
/// import on the second machine its `ssh mini` reaches fails.
fn failing_machines(config: Option<&str>) -> (Fixture, Fixture) {
    let (here, there) = (Fixture::with_config(config), Fixture::new());
    install_ssh_to(&here, &there);
    (here, there)
}

/// Whether `fixture`'s state directory keeps packages of failed moves,
/// which a failed move no longer leaves.
fn keeps_unmoved_packages(fixture: &Fixture) -> bool {
    fixture.root.path().join("state/unmoved").exists()
}

#[test]
fn a_failed_move_leaves_the_workspace_here_and_restarts_its_agent() {
    let (here, _there) = failing_machines(Some(&agent_config()));
    // Queued restores start in detached zmx sessions.
    install_test_script(here.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let (agent, path) = start_handed_agent(&here);

    let shoal = support::shoal_binary();
    let failed = here.run(&[
        "--json",
        "move",
        "--ssh",
        "mini",
        &here.id("handed"),
        "--shoal",
        shoal,
    ]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    let report: Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(report["moved"], serde_json::json!([]), "{report}");
    assert!(agent.wait_with_output().unwrap().status.success());
    wait_until("agent restarted here", || {
        path.join("agent-restarted").exists()
    });
    assert_eq!(here.ok(&["list"])[0]["name"], "handed");
    assert!(!keeps_unmoved_packages(&here));
    fs::write(path.join("release"), "").unwrap();
    wait_zmx_sessions_ended(here.root.path());
}

#[test]
fn a_failed_move_leaves_the_chat_here_and_restores_its_agent() {
    let here = super::restarts::parent_fixture();
    // The other machine has not registered the chat's repository and cannot
    // clone it from its origin.
    let origin = here.root.path().join("gone.git");
    let origin = format!("file://{}", origin.display());
    git(&here.repo, &["remote", "add", "origin", &origin]);
    let there = Fixture::new();
    install_ssh_to(&here, &there);
    let home = here.root.path().to_owned();

    super::chat_stops::run_chat_until_stopped(&here, "talk", None, &[], || {
        let shoal = support::shoal_binary();
        let talk = here.id("talk");
        let failed = here.run(&["move", "--ssh", "mini", &talk, "--shoal", shoal, "--yes"]);
        assert!(!failed.status.success(), "{}", printed(&failed));
    });
    wait_until("chat restored", || home.join("chat-restored").exists());
    assert!(!keeps_unmoved_packages(&here));
    here.ok(&["rm", &here.id("talk"), "--yes"]);
    wait_zmx_sessions_ended(&home);
}

/// Wrap `fixture`'s `ssh mini` so the shell commands `before` run before
/// each import there and `after` after it, which then exits with the
/// import's status unless `after` exits.
fn wrap_imports(fixture: &Fixture, before: &str, after: &str) {
    let bin = fixture.root.path().join("bin");
    fs::rename(bin.join("ssh"), bin.join("ssh-mini")).unwrap();
    let ssh = bin.join("ssh-mini");
    install_test_script(
        bin.join("ssh"),
        format!(
            "#!/bin/sh\n\
             case \"$*\" in *'restore --from'*) \
             {before}\n'{ssh}' \"$@\"; status=$?\n{after}\nexit $status;; \
             esac\n\
             exec '{ssh}' \"$@\"\n",
            ssh = ssh.display()
        ),
    );
}

/// `shoal move --ssh mini` of `space` from `here`, which fails, and its
/// report's failure.
fn failed_move(here: &Fixture, space: &str) -> String {
    let shoal = support::shoal_binary();
    let id = here.id(space);
    let moved = here.run(&["--json", "move", "--ssh", "mini", &id, "--shoal", shoal]);
    assert!(!moved.status.success(), "{}", printed(&moved));
    let report: Value = serde_json::from_slice(&moved.stdout).unwrap();
    report["failed"][0].to_string()
}

#[test]
fn a_workspace_changed_after_its_export_stays_here_too() {
    let (here, there) = two_machines(None);
    let workspace = here.add("changing");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    // The import there runs once a commit here changed the workspace.
    let commit = format!(
        "git -C '{}' -c user.name=t -c user.email=t@t commit -q --allow-empty -m newer || exit 3",
        path.display()
    );
    wrap_imports(&here, &commit, "");

    let failure = failed_move(&here, "changing");
    assert!(failure.contains("exists here and on mini"), "{failure}");
    assert!(path.exists());
    let listed = there.ok(&["list"]);
    assert_eq!(listed[0]["name"], "changing", "{listed}");
}

#[test]
fn a_move_whose_import_may_have_arrived_stays_here_stopped() {
    let (here, there) = two_machines(None);
    let workspace = here.add("dropped");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    // The connection drops once the import there finished.
    wrap_imports(&here, "", "exit 255");

    let failure = failed_move(&here, "dropped");
    assert!(failure.contains("may already have it"), "{failure}");
    assert!(path.exists());
    let listed = there.ok(&["list"]);
    assert_eq!(listed[0]["name"], "dropped", "{listed}");
}

#[test]
fn a_move_whose_setup_fails_there_stays_here_stopped() {
    let (here, there) = two_machines(None);
    let workspace = here.add("unready");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    // Its post-setup hook fails on the other machine, once the import there
    // recorded the workspace.
    install_test_script(
        path.join("post-setup.sh"),
        "#!/bin/sh\nif [ -e \"$HOME/fail-post-setup\" ]; then exit 3; fi\n",
    );
    commit_resource_config(&path, "hooks.post_setup = 'post-setup.sh'\n");
    fs::write(there.root.path().join("fail-post-setup"), "").unwrap();

    let failure = failed_move(&here, "unready");
    assert!(failure.contains("may already have it"), "{failure}");
    assert!(path.exists());
    let listed = there.ok(&["list"]);
    assert_eq!(listed[0]["name"], "unready", "{listed}");
}

#[test]
fn move_ssh_keep_copies_workspaces_there_and_leaves_them_here() {
    let (here, there) = two_machines(None);
    let paths: Vec<_> = ["first", "second"]
        .into_iter()
        .map(|name| {
            let workspace = here.add(name);
            let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
            fs::write(path.join("notes"), format!("{name}\n")).unwrap();
            path
        })
        .collect();
    let shoal = support::shoal_binary();
    let (first, second) = (here.id("first"), here.id("second"));
    let ssh = |extra: &[&'static str]| {
        let mut args = vec!["move", "--ssh", "mini", &first, &second, "--keep"];
        args.extend(extra);
        args.extend(["--shoal", shoal]);
        args
    };

    // A checkpoint number names one workspace's checkpoint.
    let refused = here.run(&ssh(&["--checkpoint", "1"]));
    assert!(!refused.status.success());
    assert_eq!(there.ok(&["list"]), serde_json::json!([]));

    let copied = here.ok(&ssh(&[]));
    assert_eq!(copied["failed"], serde_json::json!([]), "{copied}");
    let copies = copied["moved"].as_array().unwrap();
    assert_eq!(copies.len(), 2, "{copied}");
    let there_root = fs::canonicalize(there.root.path()).unwrap();
    for ((copy, path), name) in copies.iter().zip(&paths).zip(["first", "second"]) {
        assert_eq!(
            fs::read_to_string(path.join("notes")).unwrap(),
            format!("{name}\n")
        );
        let copy_path = Path::new(copy["arrived"]["space"]["path"].as_str().unwrap());
        assert!(copy_path.starts_with(&there_root), "{copied}");
        assert_eq!(
            fs::read_to_string(copy_path.join("notes")).unwrap(),
            format!("{name}\n")
        );
    }
    assert_eq!(here.ok(&["list"]).as_array().unwrap().len(), 2);
}

#[test]
fn export_all_checks_every_workspace_first_and_import_takes_the_directory() {
    let fixture = Fixture::new();
    // Once the test arms it, the post-setup hook fails in the second workspace.
    let armed = fixture.root.path().join("fail-post-setup");
    install_test_script(
        fixture.repo.join("post-setup.sh"),
        format!(
            "#!/bin/sh\nif [ -e '{}' ]; then case \"$PWD\" in */second) exit 3;; esac; fi\n",
            armed.display()
        ),
    );
    commit_resource_config(&fixture.repo, "hooks.post_setup = 'post-setup.sh'\n");
    let paths: Vec<_> = ["first", "second"]
        .into_iter()
        .map(|name| {
            let workspace = fixture.add(name);
            let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
            fs::write(path.join("notes"), format!("{name}\n")).unwrap();
            path
        })
        .collect();
    fixture.ok(&[
        "acquire",
        "hold",
        "--space",
        &fixture.id("second"),
        "--name",
        "review",
    ]);
    let repo = fixture.repo.to_str().unwrap();
    let directory = fixture.root.path().join("exports");
    // Each export's file is named after its space's ID.
    let files = ["first", "second"].map(|name| format!("{}.shoal", fixture.id(name)));
    let export = |extra: &[&str]| {
        let mut args = vec!["move", "--repo", repo, "--all", "-o"];
        args.push(directory.to_str().unwrap());
        args.extend(extra);
        fixture.run(&args)
    };

    // The hold on one workspace keeps both.
    let refused = export(&[]);
    assert!(!refused.status.success());
    assert!(paths.iter().all(|path| path.exists()));
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
    // So does a file that one of them would overwrite.
    fs::write(directory.join(&files[0]), "").unwrap();
    let refused = export(&["--yes"]);
    assert!(!refused.status.success());
    assert!(paths.iter().all(|path| path.exists()));
    fs::remove_file(directory.join(&files[0])).unwrap();
    // So does one still in a lifecycle operation, which removal refuses.
    let mut db =
        shoal_store::test_support::open_database(fixture.root.path().join("state/state.db"))
            .unwrap();
    let second = fixture.id("second");
    let mut set_state = |state| {
        shoal_store::test_support::lifecycles::put_workspace_in(&mut db, &second, state).unwrap()
    };
    set_state(shoal_protocol::state::WorkspaceState::Updating);
    let refused = export(&["--yes"]);
    assert!(!refused.status.success());
    assert!(paths.iter().all(|path| path.exists()));
    set_state(shoal_protocol::state::WorkspaceState::Ready);

    let exported = export(&["--yes", "--json"]);
    assert!(exported.status.success(), "{}", printed(&exported));
    let exported: Value = serde_json::from_slice(&exported.stdout).unwrap();
    let names: Vec<_> = exported["moved"]
        .as_array()
        .unwrap()
        .iter()
        .map(|export| export["manifest"]["record"]["name"].clone())
        .collect();
    assert_eq!(names, ["first", "second"]);
    assert_eq!(exported["failed"], serde_json::json!([]));
    assert!(paths.iter().all(|path| !path.exists()));
    assert!(files.iter().all(|file| directory.join(file).exists()));

    // A file that is no export fails alone; the others import, and a failed
    // post-setup hook fails its file without removing the workspace.
    fs::write(directory.join("broken.shoal"), "not an export\n").unwrap();
    fs::write(&armed, "").unwrap();
    let imported = fixture
        .command()
        .args([
            "--json",
            "restore",
            "--from",
            directory.to_str().unwrap(),
            "--repo",
            repo,
            "--no-resume",
        ])
        .output()
        .unwrap();
    assert_eq!(imported.status.code(), Some(1), "{}", printed(&imported));
    let imported: Value = serde_json::from_slice(&imported.stdout).unwrap();
    let names: Vec<_> = imported["imported"]
        .as_array()
        .unwrap()
        .iter()
        .map(|import| import["space"]["name"].clone())
        .collect();
    assert_eq!(names.len(), 2, "{imported}");
    assert!(
        names.contains(&"first".into()) && names.contains(&"second".into()),
        "{names:?}"
    );
    let mut failed: Vec<_> = imported["failed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|failure| {
            Path::new(failure["file"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    failed.sort();
    let mut expected = ["broken.shoal".to_owned(), files[1].clone()];
    expected.sort();
    assert_eq!(failed, expected, "{imported}");
    for (path, name) in paths.iter().zip(["first", "second"]) {
        assert_eq!(
            fs::read_to_string(path.join("notes")).unwrap(),
            format!("{name}\n")
        );
    }
}

#[test]
fn export_all_keep_copies_every_space_past_one_that_cannot_be_copied() {
    let fixture = Fixture::new();
    let paths: Vec<_> = ["first", "second"]
        .into_iter()
        .map(|name| Path::new(fixture.add(name)["path"].as_str().unwrap()).to_owned())
        .collect();
    let repo = fixture.repo.to_str().unwrap();
    let directory = fixture.root.path().join("copies");
    fs::create_dir(&directory).unwrap();
    let files = ["first", "second"].map(|name| format!("{}.shoal", fixture.id(name)));
    // The file the first copy would overwrite fails that copy alone.
    fs::write(directory.join(&files[0]), "").unwrap();
    let copied = fixture
        .command()
        .args(["--json", "move", "--repo", repo, "--all", "--keep"])
        .args(["-o", directory.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(copied.status.code(), Some(1), "{}", printed(&copied));
    let copied: Value = serde_json::from_slice(&copied.stdout).unwrap();
    let names: Vec<_> = copied["moved"]
        .as_array()
        .unwrap()
        .iter()
        .map(|export| export["manifest"]["record"]["name"].clone())
        .collect();
    assert_eq!(names, ["second"], "{copied}");
    assert_eq!(copied["failed"][0]["name"], "first", "{copied}");
    assert!(paths.iter().all(|path| path.exists()));
    assert!(fs::metadata(directory.join(&files[1])).unwrap().len() > 0);
}

#[test]
fn export_of_several_workspaces_writes_a_file_each_to_the_directory() {
    let fixture = Fixture::new();
    let paths: Vec<_> = ["first", "second", "third"]
        .into_iter()
        .map(|name| PathBuf::from(fixture.add(name)["path"].as_str().unwrap()))
        .collect();
    let directory = fixture.root.path().join("exports");
    let ids = ["first", "second", "third"].map(|name| fixture.id(name));
    let refused = fixture.run(&[
        "move",
        &fixture.id("first"),
        &fixture.id("second"),
        "-o",
        "-",
    ]);
    assert!(!refused.status.success());
    assert!(paths.iter().all(|path| path.exists()));
    let output = directory.to_str().unwrap();
    let exported = fixture.ok(&[
        "move",
        &fixture.id("first"),
        &fixture.id("second"),
        "-o",
        output,
        "--yes",
    ]);
    assert_eq!(exported["moved"].as_array().unwrap().len(), 2, "{exported}");
    assert_eq!(exported["failed"], serde_json::json!([]));
    for id in &ids[..2] {
        assert!(directory.join(format!("{id}.shoal")).exists());
    }
    assert!(!paths[0].exists() && !paths[1].exists() && paths[2].exists());
    // An existing file is refused before the picker opens.
    let existing = fixture.root.path().join("existing.shoal");
    fs::write(&existing, "").unwrap();
    let (refused, rows) = fixture.pick(&["move", "-o", existing.to_str().unwrap()], "", "");
    assert!(!refused.status.success(), "{}", printed(&refused));
    assert!(rows.is_empty(), "{rows}");
    // An existing directory takes the workspaces the picker selects.
    let third = fixture.ok(&["status", &fixture.id("third")])["workspace"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (picked, _) = fixture.pick(&["move", "-o", output, "--yes"], &third, "");
    assert!(picked.status.success(), "{}", printed(&picked));
    assert!(directory.join(format!("{}.shoal", ids[2])).exists());
    assert!(!paths[2].exists());
}

/// A move without a destination is refused without a terminal, naming the
/// destination flags, and on one asks for the destination's kind, then its
/// path.
#[test]
fn a_move_without_a_destination_asks_for_one_on_a_terminal() {
    let fixture = Fixture::new();
    let workspace = fixture.add("asked");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    let id = fixture.id("asked");
    fixture.add("other");
    let other = fixture.id("other");

    let refused = fixture.run(&["move", &id]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(
        error.contains("missing destination"),
        "{}",
        printed(&refused)
    );
    assert!(path.exists());
    // A space or repository that does not exist, or a checkpoint of several
    // spaces, is refused before the picker.
    let checkpoint = ["move", &id, &other, "--keep", "--checkpoint", "1"];
    for invalid in [
        &["move", "999"][..],
        &["move", "--repo", "missing", "--all"],
        &checkpoint,
    ] {
        let (refused, rows) = fixture.pick(invalid, "1", "unused\n");
        assert!(!refused.status.success(), "{}", printed(&refused));
        assert!(rows.is_empty(), "{rows}");
    }

    // The kind picker lists SSH first, so its row 1 is a file.
    let file = fixture.root.path().join("asked.shoal");
    let typed = format!("{}\n", file.display());
    let (moved, _) = fixture.pick(&["move", &id], "1", &typed);
    assert!(moved.status.success(), "{}", printed(&moved));
    assert!(file.exists() && !path.exists());
}

// A reader that goes away still lets the temporary archive be removed.
#[test]
fn streaming_export_to_a_closed_reader_removes_its_temporary_archive() {
    let fixture = Fixture::new();
    fixture.add("streamed");
    let temporary = fixture.root.path().join("cli-tmp");
    fs::create_dir(&temporary).unwrap();
    let exported = support::close_stdout(&mut fixture.command())
        .args(["move", &fixture.id("streamed"), "-o", "-"])
        .env("TMPDIR", &temporary)
        .output()
        .unwrap();
    assert_eq!(exported.status.code(), Some(141), "{}", printed(&exported));
    assert!(exported.stderr.is_empty(), "{}", printed(&exported));
    assert_eq!(fs::read_dir(&temporary).unwrap().count(), 0);
}

#[test]
fn streaming_export_refuses_a_herdr_tab_that_closes_with_the_workspace() {
    let fixture = Fixture::new();
    install_fake_herdr(&fixture);
    let workspace = fixture.add("tabbed");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    // The pane's watcher records that its tab closes with the workspace.
    let state = fixture
        .root
        .path()
        .join("state/workspaces")
        .join(workspace["id"].as_str().unwrap());
    fs::create_dir_all(&state).unwrap();
    fs::write(state.join("closing-herdr-w1:p7"), "").unwrap();
    let export = |pane: &str| {
        fixture
            .command()
            .args(["move", &fixture.id("tabbed"), "-o", "-"])
            .env("HERDR_ENV", "1")
            .env("HERDR_PANE_ID", pane)
            .output()
            .unwrap()
    };
    let refuses = |pane: &str| {
        let refused = export(pane);
        assert!(!refused.status.success());
        assert!(refused.stdout.is_empty());
        assert!(path.exists());
    };
    // The watched pane, and another pane of its tab, which closes with it.
    refuses("w1:p7");
    refuses("w1:p7.2");
    // Watchers of earlier releases mark the tab itself.
    fs::remove_file(state.join("closing-herdr-w1:p7")).unwrap();
    for marker in ["closing-herdr-w1:t7", "closing-tab-w1:t7"] {
        fs::write(state.join(marker), "").unwrap();
        refuses("w1:p7");
        fs::remove_file(state.join(marker)).unwrap();
    }
    fs::write(state.join("closing-herdr-w1:p7"), "").unwrap();
    // A pane of another tab keeps its stream.
    let exported = export("w1:p8");
    assert!(exported.status.success(), "{}", printed(&exported));
    assert!(exported.stdout.starts_with(b"shoal workspace "));
    assert!(!path.exists());
}

#[test]
fn export_finishes_when_its_terminal_ends_after_the_removal() {
    // The removal hook holds the daemon between removal and the export, as
    // long as closing a workspace's Herdr tab would take.
    let fixture = Fixture::with_config(Some("hooks.post_remove = 'hold.sh'\n"));
    install_test_script(
        fixture.repo.join("hold.sh"),
        "#!/bin/sh\ntouch removed\ni=0\nwhile [ ! -e go ] && [ $i -lt 50 ]; do sleep 1; i=$((i + 1)); done\n",
    );
    let workspace = fixture.add("cut");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    fs::write(path.join("notes"), "draft\n").unwrap();
    let file = fixture.root.path().join("cut.shoal");
    let mut export = fixture
        .command()
        .args(["move", &fixture.id("cut"), "-o", file.to_str().unwrap()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("workspace removed", || {
        fixture.repo.join("removed").exists()
    });
    export.kill().unwrap();
    export.wait().unwrap();
    fs::write(fixture.repo.join("go"), "").unwrap();

    wait_until("export written", || file.exists());
    let repo = fixture.repo.to_str().unwrap();
    let imported = fixture.ok(&[
        "restore",
        "--from",
        file.to_str().unwrap(),
        "--repo",
        repo,
        "--no-resume",
    ]);
    assert_eq!(imported["space"]["name"], "cut");
    assert_eq!(fs::read_to_string(path.join("notes")).unwrap(), "draft\n");
}

#[test]
fn import_on_the_exporting_machine_continues_the_session_unless_told_not_to() {
    let fixture = Fixture::with_config(Some("[agents.claude]\ncommand = ['sh', './agent.sh']\n"));
    let workspace = fixture.add("carried");
    let path = Path::new(workspace["path"].as_str().unwrap());
    // The agent reports its session as Claude Code's hooks do, also when it
    // resumes one, then quits.
    fs::write(
        path.join("agent.sh"),
        format!(
            "session=carried-session\n\
             if [ \"$1\" = --resume ]; then printf '%s' \"$2\" > resumed; session=$2; fi\n\
             printf '{{\"session_id\":\"%s\"}}' \"$session\" | '{}' internal agent-state idle >/dev/null || exit 3\n",
            support::shoal_binary()
        ),
    )
    .unwrap();
    let output = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("carried"),
            "--here",
            "--agent",
            "claude",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let file = fixture.root.path().join("carried.shoal");
    let file = file.to_str().unwrap();
    let repo = fixture.repo.to_str().unwrap();
    let resume = || {
        let output = fixture
            .command()
            .current_dir(path)
            .args(["resume", "--focus"])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
    };

    let exported = fixture.ok(&["move", &fixture.id("carried"), "-o", file]);
    // The import trusts the workspace's path for the agent it resumes there.
    let config = fixture.root.path().join(".claude.json");
    fs::remove_file(&config).unwrap();
    let imported = fixture.ok(&["restore", "--from", file, "--repo", repo, "--no-resume"]);
    assert_eq!(imported["warnings"], serde_json::json!([]));
    // A machine without an ID cannot tell it exported the workspace.
    if exported["moved"][0]["manifest"]["sessions"]["machine"].is_null() {
        resume();
        assert!(!path.join("resumed").exists());
        return;
    }
    let checkout = fs::canonicalize(&fixture.repo).unwrap();
    let root: Value = serde_json::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
    assert_eq!(
        root["projects"][checkout.to_str().unwrap()]["hasTrustDialogAccepted"],
        true
    );
    resume();
    assert_eq!(
        fs::read_to_string(path.join("resumed")).unwrap(),
        "carried-session"
    );

    // --new-sessions starts the agent over on this machine too.
    fs::remove_file(path.join("resumed")).unwrap();
    fs::remove_file(file).unwrap();
    let exported = fixture.ok(&["move", &fixture.id("carried"), "-o", file]);
    assert_eq!(
        exported["moved"][0]["manifest"]["sessions"]["last_sessions"][0]["session"],
        "carried-session",
        "{exported}"
    );
    fixture.ok(&[
        "restore",
        "--from",
        file,
        "--repo",
        repo,
        "--new-sessions",
        "--no-resume",
    ]);
    resume();
    assert!(!path.join("resumed").exists());
}

#[test]
fn export_carries_session_files_that_import_puts_back() {
    let fixture = Fixture::with_config(Some("[agents.claude]\ncommand = ['sh', './agent.sh']\n"));
    let workspace = fixture.add("transcript");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(
        path.join("agent.sh"),
        format!(
            "session=moved-session\n\
             if [ \"$1\" = --resume ]; then printf '%s' \"$2\" > resumed; session=$2; fi\n\
             printf '{{\"session_id\":\"%s\"}}' \"$session\" | '{}' internal agent-state idle >/dev/null || exit 3\n",
            support::shoal_binary()
        ),
    )
    .unwrap();
    let output = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("transcript"),
            "--here",
            "--agent",
            "claude",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    // Claude Code keeps the transcript in its project's directory, beside a
    // directory of the session's subagents, and another session's files.
    let projects = fixture.root.path().join(".claude/projects");
    let project = projects.join("-elsewhere");
    fs::create_dir_all(project.join("moved-session/subagents")).unwrap();
    fs::write(project.join("moved-session.jsonl"), "{\"turn\":1}\n").unwrap();
    fs::write(project.join("moved-session/subagents/a.jsonl"), "sub\n").unwrap();
    fs::write(project.join("other-session.jsonl"), "other\n").unwrap();

    let file = fixture.root.path().join("transcript.shoal");
    let file = file.to_str().unwrap();
    let exported = fixture.ok(&["move", &fixture.id("transcript"), "-o", file]);
    let carried: Vec<_> = exported["moved"][0]["manifest"]["session_files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        carried,
        [
            "-elsewhere/moved-session.jsonl",
            "-elsewhere/moved-session/subagents/a.jsonl"
        ],
        "{exported}"
    );

    // The importing machine has none of them; the import puts them back, and
    // the agent continues its session.
    fs::remove_dir_all(&projects).unwrap();
    // The import records the workspace but cannot open it while another
    // branch has its name; its sessions still arrive, with the restore that
    // opens it.
    import_without_opening(&fixture, file, "transcript");
    restore_with_user_files(&fixture, "transcript");
    assert_eq!(
        fs::read_to_string(project.join("moved-session.jsonl")).unwrap(),
        "{\"turn\":1}\n"
    );
    assert_eq!(
        fs::read_to_string(project.join("moved-session/subagents/a.jsonl")).unwrap(),
        "sub\n"
    );
    assert!(!project.join("other-session.jsonl").exists());
    let output = fixture
        .command()
        .current_dir(path)
        .args(["resume", "--focus"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        fs::read_to_string(path.join("resumed")).unwrap(),
        "moved-session"
    );
}

/// A fixture whose chat agent reports its session as Claude Code's hook
/// does, then talks until a signal ends it; resumed, it only records its
/// arguments.
fn chat_moving_fixture() -> Fixture {
    let fixture = Fixture::with_config(Some(CHAT_AGENT_CONFIG));
    fs::write(fixture.repo.join("chat-agent.sh"), chat_agent()).unwrap();
    fixture
}

/// The config of machines whose chat agent runs `chat-agent.sh` where the
/// chat runs.
const CHAT_AGENT_CONFIG: &str = "[agents.claude]\ncommand = ['sh', './chat-agent.sh']\n";

/// A chat agent that reports its session as Claude Code's hook does, then
/// talks until a signal ends it; resumed, it only records its arguments.
fn chat_agent() -> String {
    format!(
        "printf '%s\\n' \"$@\" > \"$HOME/chat-args\"\n\
         case \" $* \" in *' --resume '*) exit 0;; esac\n\
         printf '{{\"session_id\":\"chat-session\"}}' | '{}' internal agent-state idle >/dev/null || exit 3\n\
         trap 'exit 0' TERM\n\
         touch \"$HOME/chat-started\"\n\
         while :; do sleep 1; done\n",
        support::shoal_binary()
    )
}

/// Add the workspace `worker` to `fixture`, whose worktree holds the chat
/// agent `agent`, and run the chat `reading` in it until `ending` ends it
/// once it started; returns the workspace.
fn chat_in_worktree(fixture: &Fixture, agent: &str, ending: impl FnOnce()) -> Value {
    let home = fixture.root.path();
    let workspace = fixture.add("worker");
    let path = PathBuf::from(workspace["path"].as_str().unwrap());
    fs::write(path.join("chat-agent.sh"), agent).unwrap();
    let worker = fixture.id("worker");
    std::thread::scope(|scope| {
        let chat = scope.spawn(|| {
            let start = [
                "start", "--in", &worker, "--mode", "chat", "--here", "--agent", "claude",
                "--name", "reading",
            ];
            fixture.interactive_command(fixture.command().current_dir(&path).args(start), "")
        });
        wait_until("chat started", || home.join("chat-started").exists());
        ending();
        let (output, transcript) = chat.join().unwrap();
        assert!(
            output.status.success(),
            "{}\n{transcript}",
            printed(&output)
        );
    });
    workspace
}

/// The directory the chat agent's transcripts go to.
fn chat_project(fixture: &Fixture) -> PathBuf {
    fixture.root.path().join(".claude/projects/-repo")
}

/// Run the chat `talk` in the repository's checkout until `ending` ends
/// it, once its agent reported its session and wrote its transcript, which
/// `ending` gets with the listed chats.
fn talk_until(fixture: &Fixture, ending: impl FnOnce(&Path, &Value)) {
    let home = fixture.root.path();
    std::thread::scope(|scope| {
        let chat = scope.spawn(|| {
            fixture.interactive_command(
                fixture.command().current_dir(&fixture.repo).args([
                    "start", "--mode", "chat", "--here", "--agent", "claude", "--name", "talk",
                ]),
                "",
            )
        });
        wait_until("chat started", || home.join("chat-started").exists());
        let chats = fixture.ok(&["list", "--chats"]);
        let space = chats[0]["id"].clone();
        let sessions = fixture.request(serde_json::json!({"space_sessions": {"space": space}}));
        assert_eq!(
            sessions["data"]["sessions"][0]["session"], "chat-session",
            "{sessions}"
        );
        let project = chat_project(fixture);
        fs::create_dir_all(&project).unwrap();
        let transcript = project.join("chat-session.jsonl");
        fs::write(&transcript, "{\"turn\":1}\n").unwrap();
        ending(&transcript, &chats);
        let (output, transcript) = chat.join().unwrap();
        assert!(
            output.status.success(),
            "{}\n{transcript}",
            printed(&output)
        );
    });
    assert_eq!(fixture.ok(&["list", "--chats"]), serde_json::json!([]));
}

/// Import the chat `id` that `file` holds on a machine without its
/// transcript, which the import puts back, and check that it opens again
/// under its ID, stopped, and that its restore continues its session.
fn import_continues_the_chat(fixture: &Fixture, file: &str, id: &str) {
    let project = chat_project(fixture);
    fs::remove_dir_all(project.parent().unwrap()).unwrap();
    let repo = fixture.repo.to_str().unwrap();
    let output = fixture
        .command()
        .env("SHOAL_DEV_USER_FILES", "1")
        .args(["restore", "--from", file, "--repo", repo, "--no-resume"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        fs::read_to_string(project.join("chat-session.jsonl")).unwrap(),
        "{\"turn\":1}\n"
    );
    let chats = fixture.ok(&["list", "--chats"]);
    assert_eq!(
        (&chats[0]["id"], support::runs(&chats[0])),
        (&Value::from(id), false),
        "{chats}"
    );
    restore_here(fixture, id);
    let args = fs::read_to_string(fixture.root.path().join("chat-args")).unwrap();
    assert!(resumes(&args, "chat-session"), "{args}");
}

/// Whether the agent's arguments `args`, one a line, resume `session`.
fn resumes(args: &str, session: &str) -> bool {
    let args: Vec<&str> = args.lines().collect();
    args.windows(2).any(|pair| pair == ["--resume", session])
}

/// Resume the agent of the space `id` in this terminal until it exits.
fn restore_here(fixture: &Fixture, id: &str) {
    let (output, transcript) =
        fixture.interactive_command(fixture.command().args(["resume", id, "--focus"]), "");
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
}

#[test]
fn a_chat_moves_with_its_session_and_continues_it() {
    let fixture = chat_moving_fixture();
    let file = fixture.root.path().join("talk.shoal");
    let file = file.to_str().unwrap();
    let mut id = String::new();
    talk_until(&fixture, |transcript, chats| {
        id = chats[0]["id"].as_str().unwrap().to_owned();
        let status = fixture.ok(&["status", &fixture.id("talk")]);
        assert_eq!(
            (
                &status["transcripts"][0]["path"],
                &status["transcripts"][0]["current"]
            ),
            (&serde_json::json!(transcript), &serde_json::json!(true)),
            "{status}"
        );

        // Run inside the chat without a target, the export never takes the
        // chat it would end under itself.
        let inside = fixture
            .command()
            .env("SHOAL_SPACE", chats[0]["id"].as_str().unwrap())
            .args(["move", "-o", file, "--yes"])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(!inside.status.success(), "{}", printed(&inside));
        assert_eq!(fixture.ok(&["list", "--chats"])[0]["name"], "talk");

        // A chat that ends alone, without holds, needs no confirmation.
        let exported = fixture.ok(&["move", &fixture.id("talk"), "-o", file]);
        let manifest = &exported["moved"][0]["manifest"];
        assert!(manifest["record"]["chat"].is_object(), "{exported}");
        assert_eq!(manifest["record"]["name"], "talk", "{exported}");
        assert_eq!(
            manifest["session_files"][0]["path"], "-repo/chat-session.jsonl",
            "{exported}"
        );
    });
    import_continues_the_chat(&fixture, file, &id);
}

#[test]
fn a_removed_chat_moves_from_its_removal_record() {
    let fixture = chat_moving_fixture();
    let mut id = String::new();
    talk_until(&fixture, |_, chats| {
        id = chats[0]["id"].as_str().unwrap().to_owned();
        fixture.ok(&["rm", "--wait", &id, "--yes"]);
    });
    let file = fixture.root.path().join("talk.shoal");
    let file = file.to_str().unwrap();

    let exported = fixture.ok(&["move", &id, "-o", file]);
    assert!(
        exported["moved"][0]["manifest"]["record"]["chat"].is_object(),
        "{exported}"
    );
    assert_eq!(
        exported["moved"][0]["manifest"]["record"]["name"], "talk",
        "{exported}"
    );
    // Standard output takes the record too, which nothing ends here.
    let streamed = fixture.run(&["move", &id, "-o", "-"]);
    assert!(streamed.status.success(), "{}", printed(&streamed));
    assert!(streamed.stdout.starts_with(b"shoal workspace "));
    let removed = fixture.ok(&["restore"])["removed"].clone();
    assert_eq!(removed[0]["workspace_id"], id.as_str(), "{removed}");
    // The record stays here, so the import elsewhere opens the chat again.
    fixture.ok(&["restore", &id, "--no-resume"]);
    fixture.ok(&["restore", &id, "--discard-agent"]);
    fixture.ok(&["rm", "--wait", &id, "--yes"]);
    import_continues_the_chat(&fixture, file, &id);
}

#[test]
fn a_workspace_moves_with_the_chat_in_its_worktree() {
    let fixture = chat_moving_fixture();
    let home = fixture.root.path();
    let workspace = chat_in_worktree(&fixture, &chat_agent(), || {
        fixture.ok(&["stop", &fixture.id("reading")]);
    });
    let worker = fixture.id("worker");
    let chat = fixture.ok(&["list", "--chats"])[0].clone();
    let file = home.join("worker.shoal");
    let file = file.to_str().unwrap();

    let exported = fixture.ok(&["move", &worker, "-o", file, "--yes"]);
    assert_eq!(
        exported["moved"][0]["manifest"]["carried"][0]["record"]["name"], "reading",
        "{exported}"
    );
    assert_eq!(fixture.ok(&["list", "--chats"]), serde_json::json!([]));
    let repo = fixture.repo.to_str().unwrap();
    let imported = fixture.run(&["restore", "--from", file, "--repo", repo, "--no-resume"]);
    assert!(imported.status.success(), "{}", printed(&imported));

    // It opens again under its ID in the worktree, stopped.
    let chats = fixture.ok(&["list", "--chats"]);
    assert_eq!(
        (
            &chats[0]["id"],
            &chats[0]["workdir"]["workspace"]["id"],
            &chats[0]["space_state"]["agent"]["state"]
        ),
        (&chat["id"], &workspace["id"], &Value::from("stopped")),
        "{chats}"
    );
}

#[test]
fn a_chat_from_a_worktree_moves_back_into_it() {
    let fixture = chat_moving_fixture();
    let home = fixture.root.path();
    let file = home.join("reading.shoal");
    let file = file.to_str().unwrap();
    // Its agent says where it ran: the worktree's copy marks it.
    let marked = format!("touch \"$HOME/in-worktree\"\n{}", chat_agent());
    let mut id = String::new();
    let workspace = chat_in_worktree(&fixture, &marked, || {
        id = fixture.id("reading");
        let exported = fixture.ok(&["move", &id, "-o", file, "--yes"]);
        let ran_in = &exported["moved"][0]["manifest"]["record"]["chat"]["workspace"]["id"];
        assert_eq!(ran_in, &fixture.ok(&["list"])[0]["id"], "{exported}");
    });
    assert_eq!(fixture.ok(&["list"])[0]["id"], workspace["id"]);
    fs::remove_file(home.join("in-worktree")).unwrap();

    let repo = fixture.repo.to_str().unwrap();
    let imported = fixture.run(&["restore", "--from", file, "--repo", repo, "--no-resume"]);
    assert!(imported.status.success(), "{}", printed(&imported));
    restore_here(&fixture, &id);
    assert!(home.join("in-worktree").exists());
    let args = fs::read_to_string(home.join("chat-args")).unwrap();
    assert!(resumes(&args, "chat-session"), "{args}");
}

#[test]
fn the_sessions_of_a_profile_only_the_workspace_defines_move_with_it() {
    let fixture = Fixture::with_config(Some("[agents.claude]\ncommand = ['sh', './agent.sh']\n"));
    let workspace = fixture.add("profiled");
    let path = Path::new(workspace["path"].as_str().unwrap());
    // Only the workspace's own config, which its removal deletes, names the
    // profile.
    fs::write(
        path.join(".shoal.toml"),
        "[agents.claude-moving]\nbase = 'claude'\n",
    )
    .unwrap();
    fs::write(
        path.join("agent.sh"),
        format!(
            "printf '{{\"session_id\":\"profiled-session\"}}' | '{}' internal agent-state idle >/dev/null || exit 3\n",
            support::shoal_binary()
        ),
    )
    .unwrap();
    let output = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("profiled"),
            "--here",
            "--agent",
            "claude-moving",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let project = fixture.root.path().join(".claude/projects/-elsewhere");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("profiled-session.jsonl"), "{}\n").unwrap();

    let file = fixture.root.path().join("profiled.shoal");
    let file = file.to_str().unwrap();
    let exported = fixture.ok(&["move", &fixture.id("profiled"), "-o", file]);
    assert_eq!(
        exported["moved"][0]["manifest"]["session_files"][0]["path"],
        "-elsewhere/profiled-session.jsonl",
        "{exported}"
    );

    // The import that cannot open the workspace cannot read its config
    // either; the restore that opens it puts the session's file in place.
    fs::remove_dir_all(&project).unwrap();
    import_without_opening(&fixture, file, "profiled");
    assert!(!project.join("profiled-session.jsonl").exists());
    restore_with_user_files(&fixture, "profiled");
    assert_eq!(
        fs::read_to_string(project.join("profiled-session.jsonl")).unwrap(),
        "{}\n"
    );
    // Placed, the daemon's kept copies go.
    let kept = path.parent().unwrap().join(".sessions");
    let left: Vec<_> = fs::read_dir(&kept)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|entry| entry.is_dir())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_carried_space_finds_its_sessions_with_a_profile_only_its_config_defines() {
    let fixture = Fixture::with_config(Some("[agents.claude]\ncommand = ['sh', './agent.sh']\n"));
    fixture.add("lead");
    let child = fixture.ok(&[
        "create",
        "--branch",
        "profiled",
        "--parent",
        &fixture.id("lead"),
    ]);
    let path = Path::new(child["path"].as_str().unwrap());
    // Only the child's own config names the profile.
    fs::write(
        path.join(".shoal.toml"),
        "[agents.claude-moving]\nbase = 'claude'\n",
    )
    .unwrap();
    fs::write(
        path.join("agent.sh"),
        format!(
            "printf '{{\"session_id\":\"profiled-session\"}}' | '{}' internal agent-state idle >/dev/null || exit 3\n",
            support::shoal_binary()
        ),
    )
    .unwrap();
    let id = fixture.id("profiled");
    let args = ["start", "--in", &id, "--here", "--agent", "claude-moving"];
    let output = (fixture.command().args(args))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let project = fixture.root.path().join(".claude/projects/-elsewhere");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("profiled-session.jsonl"), "{}\n").unwrap();

    let file = fixture.root.path().join("lead.shoal");
    let file = file.to_str().unwrap();
    let exported = fixture.ok(&["move", &fixture.id("lead"), "-o", file, "--yes"]);

    assert_eq!(
        exported["moved"][0]["manifest"]["session_files"][0]["path"],
        "-elsewhere/profiled-session.jsonl",
        "{exported}"
    );
}

#[test]
fn a_restore_that_places_no_session_files_keeps_them_for_the_next() {
    let fixture = Fixture::with_config(Some("[agents.claude]\ncommand = ['sh', './agent.sh']\n"));
    let workspace = fixture.add("unplaced");
    let path = Path::new(workspace["path"].as_str().unwrap());
    fs::write(
        path.join("agent.sh"),
        format!(
            "printf '{{\"session_id\":\"unplaced-session\"}}' | '{}' internal agent-state idle >/dev/null || exit 3\n",
            support::shoal_binary()
        ),
    )
    .unwrap();
    let output = fixture
        .command()
        .args([
            "start",
            "--in",
            &fixture.id("unplaced"),
            "--here",
            "--agent",
            "claude",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let project = fixture.root.path().join(".claude/projects/-elsewhere");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("unplaced-session.jsonl"), "{}\n").unwrap();
    let file = fixture.root.path().join("unplaced.shoal");
    let file = file.to_str().unwrap();
    fixture.ok(&["move", &fixture.id("unplaced"), "-o", file]);
    fs::remove_dir_all(&project).unwrap();
    import_without_opening(&fixture, file, "unplaced");

    // A development build leaves the agents' files to the installed Shoal,
    // so the daemon keeps its copy.
    let restored = fixture
        .command()
        .env_remove("SHOAL_DEV_USER_FILES")
        .args(["--json", "restore", &fixture.id("unplaced"), "--no-resume"])
        .output()
        .unwrap();
    assert!(restored.status.success(), "{}", printed(&restored));
    assert!(!project.join("unplaced-session.jsonl").exists());
    let kept = path.parent().unwrap().join(".sessions");
    let left: Vec<_> = fs::read_dir(&kept)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|entry| entry.is_dir())
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");

    // The workspace's next removal record lists them, so the next restore
    // puts them in place.
    fixture.ok(&["rm", "--wait", &fixture.id("unplaced"), "--yes"]);
    restore_with_user_files(&fixture, "unplaced");
    assert_eq!(
        fs::read_to_string(project.join("unplaced-session.jsonl")).unwrap(),
        "{}\n"
    );
}

/// Import the export `file` while a branch named `branch`, the workspace's,
/// and the one named after its short commit, which would take it instead,
/// have another history, so the import records the workspace without
/// opening it, then delete those branches. A development build leaves
/// agents' files to the installed Shoal unless told otherwise.
fn import_without_opening(fixture: &Fixture, file: &str, branch: &str) {
    // The manifest is the package's second line, before its bundle.
    let package = fs::read(file).unwrap();
    let manifest = package.split(|&byte| byte == b'\n').nth(1).unwrap();
    let manifest: Value = serde_json::from_slice(manifest).unwrap();
    let head = manifest["record"]["checkpoint"]["head"].as_str().unwrap();
    let branches = [branch, &head[..7]];
    let tree = git(&fixture.repo, &["write-tree"]);
    let unrelated = git_with_identity(
        &fixture.repo,
        &["commit-tree", tree.trim(), "-m", "Another history"],
    );
    for branch in branches {
        git(&fixture.repo, &["branch", "-f", branch, unrelated.trim()]);
    }
    let repo = fixture.repo.to_str().unwrap();
    let imported = fixture
        .command()
        .env("SHOAL_DEV_USER_FILES", "1")
        .args([
            "--json",
            "restore",
            "--from",
            file,
            "--repo",
            repo,
            "--no-resume",
        ])
        .output()
        .unwrap();
    assert!(!imported.status.success(), "{}", printed(&imported));
    for branch in branches {
        git(&fixture.repo, &["branch", "-D", branch]);
    }
}

/// Restore the removed `workspace`, letting the development build put its
/// agents' session files in place, and keep its agents saved.
fn restore_with_user_files(fixture: &Fixture, workspace: &str) {
    let restored = fixture
        .command()
        .env("SHOAL_DEV_USER_FILES", "1")
        .args(["--json", "restore", &fixture.id(workspace), "--no-resume"])
        .output()
        .unwrap();
    assert!(restored.status.success(), "{}", printed(&restored));
}

#[test]
fn exporting_a_parent_takes_its_children_which_import_opens_below_it() {
    let fixture = Fixture::new();
    let parent = PathBuf::from(fixture.add("parent")["path"].as_str().unwrap());
    let child = fixture.ok(&[
        "create",
        "--branch",
        "child",
        "--parent",
        &fixture.id("parent"),
    ]);
    let child = PathBuf::from(child["path"].as_str().unwrap());
    fs::write(child.join("notes"), "draft\n").unwrap();
    let ids = ["parent", "child"].map(|name| fixture.id(name));
    let file = fixture.root.path().join("parent.shoal");
    let file = file.to_str().unwrap();
    let export = |extra: &[&str]| {
        let mut args = vec!["move", &ids[0], "-o", file];
        args.extend(extra);
        fixture.run(&args)
    };

    // Ending the child too needs confirming.
    assert!(!export(&[]).status.success());
    assert!(parent.exists() && child.exists());
    let exported = export(&["--yes", "--json"]);
    assert!(exported.status.success(), "{}", printed(&exported));
    let exported: Value = serde_json::from_slice(&exported.stdout).unwrap();
    let carried = &exported["moved"][0]["manifest"]["carried"];
    assert_eq!(carried[0]["record"]["workspace_id"], ids[1], "{exported}");
    assert!(!parent.exists() && !child.exists());

    let repo = fixture.repo.to_str().unwrap();
    let imported = fixture.run(&["restore", "--from", file, "--repo", repo, "--no-resume"]);
    assert!(imported.status.success(), "{}", printed(&imported));
    assert_eq!(fs::read_to_string(child.join("notes")).unwrap(), "draft\n");
    let status = fixture.ok(&["status", &ids[1]]);
    assert_eq!(status["workspace"]["parent"]["id"], ids[0], "{status}");
}

#[test]
fn an_import_whose_carried_space_fails_to_open_fails() {
    let fixture = Fixture::new();
    // Once the test arms it, the post-setup hook fails in the child.
    let armed = fixture.root.path().join("fail-post-setup");
    install_test_script(
        fixture.repo.join("post-setup.sh"),
        format!(
            "#!/bin/sh\nif [ -e '{}' ]; then case \"$PWD\" in */child) exit 3;; esac; fi\n",
            armed.display()
        ),
    );
    commit_resource_config(&fixture.repo, "hooks.post_setup = 'post-setup.sh'\n");
    fixture.add("parent");
    fixture.ok(&[
        "create",
        "--branch",
        "child",
        "--parent",
        &fixture.id("parent"),
    ]);
    let file = fixture.root.path().join("parent.shoal");
    let file = file.to_str().unwrap();
    fixture.ok(&["move", &fixture.id("parent"), "-o", file, "--yes"]);
    fs::write(&armed, "").unwrap();

    let repo = fixture.repo.to_str().unwrap();
    let imported = fixture.run(&["restore", "--from", file, "--repo", repo, "--no-resume"]);

    assert!(!imported.status.success(), "{}", printed(&imported));
    let stderr = String::from_utf8_lossy(&imported.stderr);
    assert!(stderr.contains("child"), "{}", printed(&imported));
}

#[test]
fn a_batch_writes_a_file_per_tree_unless_children_stay() {
    let fixture = Fixture::new();
    let split = |parent: &str, name: &str| {
        fixture.add(parent);
        let child = fixture.ok(&["create", "--branch", name, "--parent", &fixture.id(parent)]);
        PathBuf::from(child["path"].as_str().unwrap())
    };
    let child = split("parent", "child");
    let kid = split("lone", "kid");
    let directory = fixture.root.path().join("exports");

    // Named together, the child goes in its parent's file.
    let (parent, below) = (fixture.id("parent"), fixture.id("child"));
    let output = directory.to_str().unwrap();
    let exported = fixture.ok(&["move", &parent, &below, "-o", output, "--yes"]);
    assert_eq!(exported["failed"], serde_json::json!([]), "{exported}");
    let files: Vec<_> = (fs::read_dir(&directory).unwrap())
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files, [format!("{parent}.shoal").as_str()]);
    assert!(!child.exists());

    // Without the spaces below, the kid stays, one level up.
    let file = fixture.root.path().join("lone.shoal");
    let lone = fixture.id("lone");
    let args = ["move", &lone, "-o", file.to_str().unwrap()];
    fixture.ok(&[&args[..], &["--no-recursive"]].concat());
    assert!(kid.exists());
    let status = fixture.ok(&["status", &fixture.id("kid")]);
    assert_eq!(status["workspace"]["parent"], Value::Null, "{status}");
}
