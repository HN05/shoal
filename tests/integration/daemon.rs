use crate::support;

use support::{daemon::DaemonGuard, home::Home, outcome::succeeded_json, printed, prompt};

use std::{
    fs,
    io::Write,
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Output, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use support::{
    cli as command, daemon_client,
    fixture::STUB_AGENT,
    wait::{try_wait_for, wait_for, wait_until},
};

use rustix::{
    io::Errno,
    process::{Pid, Signal, WaitOptions},
};
use serde_json::{Value, json};
use shoal_store::test_support::refusals::{Changes, Refusal};

struct Daemon {
    // Dropped first, so the daemon stops before its home goes.
    guard: DaemonGuard,
    root: Home,
}

impl Daemon {
    fn start() -> Self {
        Self::with_path(None)
    }

    fn with_path(path: Option<&Path>) -> Self {
        let root = Home::new();
        let mut launch = command(root.path());
        if let Some(path) = path {
            launch.env("PATH", path);
        }
        let guard = DaemonGuard::start(root.path(), &mut launch);
        Self { guard, root }
    }

    fn run(&self, args: &[&str]) -> Output {
        command(self.root.path()).args(args).output().unwrap()
    }

    fn socket(&self) -> UnixStream {
        daemon_client::connect(self.root.path())
    }

    fn request(&self, request: &Value) -> Value {
        daemon_client::exchange(self.root.path(), request)
    }
}

#[test]
fn a_live_database_copy_is_private_and_never_overwrites_a_file() {
    let daemon = Daemon::start();
    let copy = daemon.root.path().join("copy.db");
    let args = ["daemon", "dump", "--database", copy.to_str().unwrap()];
    let output = daemon.run(&args);
    assert!(output.status.success(), "{}", printed(&output));
    let mode = copy.metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0);
    let db = shoal_store::test_support::open_database(&copy).unwrap();
    let check: String = db
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    drop(db);
    fs::write(&copy, "keep").unwrap();
    let refused = daemon.run(&args);
    assert!(!refused.status.success(), "{}", printed(&refused));
    assert_eq!(fs::read_to_string(copy).unwrap(), "keep");
}

#[test]
fn daemon_guard_reaps_child_when_a_test_panics() {
    let root = Home::new();
    let pid = std::cell::Cell::new(None);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let daemon = DaemonGuard::start(root.path(), &mut command(root.path()));
        pid.set(Some(daemon.child.id()));
        panic!("simulate a failed test assertion");
    }));
    assert!(result.is_err());
    let pid = support::pid(pid.get().unwrap());
    // A reaped child is no longer waitable; a running or zombie child is.
    assert_eq!(
        rustix::process::waitpid(Some(pid), WaitOptions::NOHANG).map(|_| ()),
        Err(Errno::CHILD)
    );
}

#[test]
fn the_daemon_points_the_state_directory_s_link_at_the_binary_it_started_through() {
    let daemon = Daemon::start();
    let link = daemon.root.path().join("state/bin/shoal");
    assert_eq!(
        fs::read_link(&link).unwrap(),
        Path::new(&support::shoal_binary())
    );
}

#[test]
fn cli_connects_to_daemon_and_stops_it() {
    let mut daemon = Daemon::start();
    let output = daemon.run(&["--json", "status"]);
    let status = succeeded_json("status", &output);
    assert_eq!(status["daemon"]["pid"], daemon.guard.child.id());
    assert_eq!(status["running"], true);
    assert_eq!(
        fs::metadata(daemon.root.path().join("state/daemon.sock"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let stopped = daemon.run(&["--json", "daemon", "stop"]);
    assert!(
        stopped.status.success(),
        "{}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    let stopped: Value = serde_json::from_slice(&stopped.stdout).unwrap();
    assert_eq!(stopped["stopped_work"], false, "{stopped}");
    assert!(daemon.guard.child.wait().unwrap().success());
    assert!(!daemon.root.path().join("state/daemon.sock").exists());
    let output = daemon.run(&["--json", "status"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["running"],
        false
    );
}

#[test]
fn managed_update_preserves_pid_ownership_and_queued_requests() {
    use std::os::unix::fs::{MetadataExt, symlink};
    let root = Home::new();
    let launcher = root.path().join("shoal");
    let gate = root.path().join("replacement-started");
    let replacement = root.path().join("replacement");
    symlink(support::shoal_binary(), &launcher).unwrap();
    support::install_test_script(
        &replacement,
        r#"#!/bin/sh
printf ready > "$SHOAL_TEST_UPDATE_GATE"
IFS= read -r resume
exec "$SHOAL_TEST_REAL_BINARY" "$@"
"#,
    );
    let log = tempfile::tempfile().unwrap();
    let mut launch = support::isolated(root.path(), &launcher);
    launch
        .args(["daemon", "run", "--managed"])
        .env("SHOAL_TEST_UPDATE_GATE", &gate)
        .env("SHOAL_TEST_REAL_BINARY", support::shoal_binary())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(log.try_clone().unwrap());
    let mut daemon = DaemonGuard {
        child: launch.spawn().unwrap(),
        stderr: Some(log),
    };
    wait_until("daemon startup", || {
        assert!(
            daemon.child.try_wait().unwrap().is_none(),
            "daemon exited during startup"
        );
        command(root.path())
            .args(["status"])
            .output()
            .unwrap()
            .status
            .success()
    });
    let socket = root.path().join("state/daemon.sock");
    let before = fs::metadata(&socket).unwrap();
    let protocol = daemon_client::protocol(root.path());
    let next = root.path().join("shoal-next");
    symlink(&replacement, &next).unwrap();
    fs::rename(next, &launcher).unwrap();
    wait_until("replacement to start", || {
        assert!(
            daemon.child.try_wait().unwrap().is_none(),
            "daemon exited before handoff"
        );
        gate.exists()
    });
    // The shim pauses between the two executables. The old daemon's socket and
    // lock must still be live, although neither daemon can serve requests yet.
    let other = command(root.path())
        .args(["daemon", "run", "--managed"])
        .output()
        .unwrap();
    assert!(!other.status.success());
    let queued = daemon_client::connect(root.path());
    // Not a status request, which a slow startup refuses instead of holding.
    daemon_client::send(
        &queued,
        &json!({"protocol":protocol,"id":42,"method":{"list_spaces":{"question":"read"}}}),
    );
    writeln!(daemon.child.stdin.as_mut().unwrap(), "resume").unwrap();
    let response = daemon_client::receive(&queued);
    assert_eq!(response["id"], 42, "{response}");
    assert_eq!(response["data"], json!([]), "{response}");
    let status = daemon_client::exchange(
        root.path(),
        &json!({"protocol":protocol,"id":43,"method":"status"}),
    );
    assert_eq!(status["data"]["pid"], daemon.child.id(), "{status}");
    let after = fs::metadata(socket).unwrap();
    assert_eq!((before.dev(), before.ino()), (after.dev(), after.ino()));
}

#[test]
fn managed_daemon_restarts_for_a_replacement_during_startup() {
    use rustix::fs::{Mode, OFlags};
    use std::os::unix::fs::symlink;
    let root = Home::new();
    let launcher = root.path().join("shoal");
    let started = root.path().join("replacement-started");
    let replacement = root.path().join("replacement");
    symlink(support::shoal_binary(), &launcher).unwrap();
    support::install_test_script(
        &replacement,
        r#"#!/bin/sh
printf ready > "$SHOAL_TEST_UPDATE_GATE"
exec "$SHOAL_TEST_REAL_BINARY" "$@"
"#,
    );
    // Startup blocks reading the global config until the test writes it.
    let config = root.path().join(".config/shoal/config.toml");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    shoal_core::test_support::make_fifo(&config);
    let mut launch = support::isolated(root.path(), &launcher);
    launch
        .args(["daemon", "run", "--managed"])
        .env("SHOAL_TEST_UPDATE_GATE", &started)
        .env("SHOAL_TEST_REAL_BINARY", support::shoal_binary())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut daemon = DaemonGuard {
        child: launch.spawn().unwrap(),
        stderr: None,
    };
    // A nonblocking writer opens only once the daemon is reading.
    let mut writer = None;
    wait_until("daemon to read its config", || {
        assert!(
            daemon.child.try_wait().unwrap().is_none(),
            "daemon exited during startup"
        );
        let flags = OFlags::WRONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        writer = rustix::fs::open(&config, flags, Mode::empty())
            .map(fs::File::from)
            .ok();
        writer.is_some()
    });
    let settled = root.path().join("config.toml");
    fs::write(&settled, "").unwrap();
    fs::rename(&settled, &config).unwrap();
    let next = root.path().join("shoal-next");
    symlink(&replacement, &next).unwrap();
    fs::rename(next, &launcher).unwrap();
    drop(writer);
    wait_until("replacement to start", || {
        assert!(
            daemon.child.try_wait().unwrap().is_none(),
            "daemon exited instead of restarting"
        );
        started.exists()
    });
    wait_until("restarted daemon", || {
        command(root.path())
            .args(["status"])
            .output()
            .unwrap()
            .status
            .success()
    });
}

#[test]
fn second_daemon_cannot_steal_the_socket() {
    let daemon = Daemon::start();
    let output = daemon.run(&["daemon", "run"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("already owns"),
        "{}",
        printed(&output)
    );
    assert!(daemon.run(&["status"]).status.success());
}

#[test]
fn protocol_rejects_bad_clients_and_remains_available() {
    let daemon = Daemon::start();
    let response = daemon.request(&json!({"protocol": 999, "id": 7, "method": "status"}));
    assert_eq!(response["id"], 7);
    assert_eq!(response["data"]["code"], "protocol_mismatch");
    let own = response["protocol"].clone();
    let response = daemon.request(&json!({"protocol": 1, "id": 8, "method": "unknown"}));
    assert_eq!(response["id"], 8);
    assert_eq!(response["data"]["code"], "protocol_mismatch");
    let response = daemon.request(&json!({"protocol": own, "id": 9, "method": "unknown"}));
    assert_eq!(response["data"]["code"], "invalid_request");
    let mut stalled = daemon.socket();
    stalled.write_all(b"{\"protocol\":").unwrap();
    assert!(daemon.run(&["status"]).status.success());
    let mut oversized = daemon.socket();
    oversized.write_all(&65537u32.to_be_bytes()).unwrap();
    assert_eq!(
        daemon_client::receive(&oversized)["data"]["code"],
        "invalid_request"
    );
    assert!(daemon.run(&["status"]).status.success());
}

#[test]
fn message_hook_gives_up_on_a_daemon_that_does_not_answer() {
    let root = Home::new();
    let _listener = support::fake_daemon::bind_fake_daemon(root.path());
    let mut hook = support::cli(root.path())
        .args(["internal", "deliver", "--integration", "claude"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    support::wait::wait_until("message hook to give up", || {
        hook.try_wait().unwrap().is_some()
    });
    let output = hook.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    assert!(output.stdout.is_empty(), "{}", printed(&output));
}

#[test]
fn socket_is_recovered_after_abrupt_exit() {
    let mut daemon = Daemon::start();
    daemon.guard.kill();
    assert!(daemon.root.path().join("state/daemon.sock").exists());
    daemon
        .guard
        .restart(daemon.root.path(), &mut command(daemon.root.path()));
}

#[test]
fn refuses_to_replace_a_regular_file_at_socket_path() {
    let root = Home::new();
    fs::create_dir(root.path().join("state")).unwrap();
    let socket = root.path().join("state/daemon.sock");
    fs::write(&socket, "keep me").unwrap();
    assert!(
        !command(root.path())
            .args(["daemon", "run"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(socket).unwrap(), "keep me");
}

#[test]
fn failed_startup_recovery_never_serves() {
    use shoal_protocol::state::WorkspaceState;
    for state in [WorkspaceState::Preparing, WorkspaceState::Ready] {
        let daemon = Daemon::start();
        let stopped = daemon.run(&["daemon", "stop"]);
        assert!(stopped.status.success(), "{}", printed(&stopped));
        // Bindings drop in reverse: the daemon, then its home.
        let Daemon { root, mut guard } = daemon;
        assert!(guard.child.wait().unwrap().success());
        let mut db =
            shoal_store::test_support::open_database(root.path().join("state/state.db")).unwrap();
        let mut repository = shoal_protocol::test_support::repository("repo", Path::new("/repo"));
        repository.workspaces_dir = "/shoal/repo".into();
        let path = Path::new("/missing/worker");
        let workspace =
            shoal_protocol::test_support::workspace("workspace", "repo", "worker", path);
        shoal_store::test_support::seeded(&mut db, |tx| {
            shoal_store::test_support::seeds::repository(tx, &repository)?;
            shoal_store::test_support::seeds::workspace(tx, &workspace)?;
            shoal_store::test_support::lifecycles::put_workspace(tx, &workspace.id, state)
        })
        .unwrap();
        // The recovery's move of the workspace appends its record to the log.
        Refusal::of(&["workspaces"], "recovery blocked")
            .only(Changes::OfKey("workspace"))
            .impose(&db)
            .unwrap();
        drop(db);
        let stderr = tempfile::NamedTempFile::new().unwrap();
        guard.child = command(root.path())
            .args(["daemon", "run"])
            .stdout(Stdio::null())
            .stderr(stderr.reopen().unwrap())
            .spawn()
            .unwrap();
        let socket = root.path().join("state/daemon.sock");
        let status = wait_for("daemon exit", || guard.child.try_wait().unwrap());
        assert!(!status.success(), "{state:?}");
        let output = fs::read_to_string(stderr.path()).unwrap();
        assert!(output.contains("recovery blocked"), "{state:?}: {output}");
        assert!(!socket.exists(), "{state:?}");
    }
}

#[test]
fn a_daemon_that_stores_no_due_times_starts_with_those_of_a_later_release() {
    use shoal_agents::queue::planned::{RequestKey, records};
    use shoal_protocol::time::UnixTime;
    const DUE_TIMES: shoal_store::Schemas = &[&shoal_agents::SCHEMA];
    let time = shoal_schedule::plan::TimeHeldUp {
        total: Duration::from_secs(900),
        overdue_since: Some(UnixTime::from_seconds(1_798_000_600)),
        due: Some(UnixTime::from_seconds(1_798_001_200)),
    };
    let request = RequestKey("build".into());
    let mut fixture = support::fixture::Base::start(Home::new(), "", "repo", &[]);

    fixture.edit_database(|mut db| {
        let tx = shoal_store::test_support::write_with(&mut db, DUE_TIMES).unwrap();
        records::store(&tx, &[(request.clone(), Some(time))]);
        tx.commit().unwrap();
    });

    let kept = shoal_store::test_support::read_with(&fixture.database(), DUE_TIMES)
        .map(|read| records::held_up(read.state()))
        .unwrap();
    assert_eq!(kept, [(request, time)].into());
}

#[test]
fn install_preview_does_not_install_a_service() {
    let root = Home::new();
    let output = command(root.path())
        .args(["--json", "daemon", "install", "--dry-run"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let definition: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(!Path::new(definition["path"].as_str().unwrap()).exists());
    assert!(!root.path().join(".config").exists());
    assert!(!root.path().join("state").exists());
}

struct IncompatibleDaemon {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl IncompatibleDaemon {
    fn listen(root: &Path, malformed: bool) -> Self {
        Self::with_version(root, malformed, false)
    }

    fn with_version(root: &Path, malformed: bool, version_mismatch: bool) -> Self {
        let listener = support::fake_daemon::bind_fake_daemon(root);
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let thread = thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                let Some(mut stream) = support::fake_daemon::try_accept(&listener) else {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                };
                let request = support::fake_daemon::read_request(&stream)
                    .expect("missing fake daemon request");
                if malformed {
                    writeln!(stream, "not json").unwrap();
                } else if version_mismatch {
                    let response = json!({
                        "type": "status",
                        "data": {"pid": 123, "version": "0.0.0", "uptime_secs": 1,
                                 "managed": false, "unread_notifications": 0,
                                 "keep_awake": {"configured": "off"},
                                 "work_memory": {"source": "load"}}
                    });
                    support::fake_daemon::write_reply(&stream, &request, response);
                } else {
                    let response = json!({
                        "type": "error",
                        "data": {"code": "protocol_mismatch", "message": "old daemon"}
                    });
                    let newer = request["protocol"].as_u64().unwrap() + 1;
                    let frame =
                        support::fake_daemon::frame_with_protocol(&request, newer, response);
                    stream.write_all(&frame).unwrap();
                }
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for IncompatibleDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap();
    }
}

#[test]
fn install_refuses_an_incompatible_daemon_without_an_installed_service() {
    let root = Home::new();
    let _daemon = IncompatibleDaemon::listen(root.path(), false);
    let output = command(root.path())
        .args(["daemon", "install"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        command(root.path())
            .args(["daemon", "install", "--dry-run"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn install_preserves_a_compatible_foreground_daemon() {
    let daemon = Daemon::start();
    let output = daemon.run(&["daemon", "install"]);
    assert!(!output.status.success());
    assert!(daemon.run(&["status"]).status.success());
}

/// launchctl and systemctl stand-ins that run a real managed daemon. Only the
/// OS command boundary is emulated: the installed definition and daemon are
/// real, and no commands reach this machine's launchd/systemd instance.
struct FakeServiceManager {
    root: Home,
    bin: std::path::PathBuf,
    pid: std::path::PathBuf,
}

impl FakeServiceManager {
    fn new() -> Self {
        let root = Home::new();
        let bin = root.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let script = r#"#!/bin/sh
if [ "$1" = --user ]; then shift; fi
start() {
  if [ -f "$FAKE_PID" ]; then return; fi
  "$SHOAL_BINARY" --state-dir "$SHOAL_TEST_STATE" daemon run --managed </dev/null >"$FAKE_LOG" 2>&1 &
  echo $! >"$FAKE_PID"
}
stop() {
  if [ -f "$FAKE_PID" ]; then
    kill "$(cat "$FAKE_PID")"
    rm "$FAKE_PID"
  fi
}
case "$1" in
  print) test -f "$FAKE_PID" ;;
  show)
    if [ "${FAKE_ACTIVE_STATE+x}" = x ]; then echo "$FAKE_ACTIVE_STATE"
    elif [ -f "$FAKE_PID" ]; then echo active
    else echo inactive
    fi ;;
  bootstrap|kickstart|start) start ;;
  kill) if [ -f "$FAKE_PID" ]; then kill "$(cat "$FAKE_PID")"; fi ;;
  bootout|stop) stop ;;
  restart) stop; start ;;
  enable|daemon-reload) exit 0 ;;
  *) exit 2 ;;
esac
"#;
        for name in ["launchctl", "systemctl"] {
            let path = bin.join(name);
            support::install_test_script_with_mode(&path, script, 0o700);
        }
        let pid = root.path().join("pid");
        Self { root, bin, pid }
    }

    fn command(&self) -> std::process::Command {
        let mut command = command(self.root.path());
        command
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    self.bin.display(),
                    support::runner_path().to_string_lossy()
                ),
            )
            .env("SHOAL_BINARY", support::shoal_binary())
            .env("SHOAL_TEST_STATE", self.root.path().join("state"))
            .env("FAKE_PID", &self.pid)
            .env("FAKE_LOG", self.root.path().join("service.log"));
        command
    }
}

impl Drop for FakeServiceManager {
    fn drop(&mut self) {
        if let Ok(pid) = fs::read_to_string(&self.pid)
            && let Some(pid) = pid.trim().parse().ok().and_then(Pid::from_raw)
        {
            let _ = rustix::process::kill_process(pid, Signal::TERM);
        }
    }
}

#[test]
fn daemon_start_offers_to_install_a_missing_service() {
    let manager = FakeServiceManager::new();
    let (output, transcript) = prompt::answer(
        manager.command().args(["daemon", "start"]),
        "n\n",
        prompt::AnswerOptions::default(),
    );
    assert!(!output.status.success(), "{transcript}");
    assert!(!manager.pid.exists());
    let (output, transcript) = prompt::answer(
        manager.command().args(["daemon", "start"]),
        "y\n",
        prompt::AnswerOptions::default(),
    );
    assert!(output.status.success(), "{transcript}");
    assert!(manager.pid.exists());
    let status = manager.command().args(["status"]).output().unwrap();
    assert!(status.status.success(), "{}", printed(&status));
}

#[test]
fn install_only_shows_shell_hint_without_startup_initialization() {
    let manager = FakeServiceManager::new();
    let check_hint = |expected, zdotdir: &std::path::Path| {
        let output = manager
            .command()
            .env("ZDOTDIR", zdotdir)
            .args(["daemon", "install"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(text.contains("Add this line"), expected, "{text}");
    };
    let home = manager.root.path();
    check_hint(true, home);
    for (file, contents, expected) in [
        (".bashrc", "# source <(shoal shell init)\n", true),
        (".zshrc", "echo 'source <(shoal shell init)'\n", true),
        (".bashrc", "source <(shoal shell init)\n", false),
        (".zshrc", "  source <(shoal  shell\tinit) # Shoal\n", false),
        (".bashrc", "eval \"$(shoal shell init)\"\n", false),
        (".zshrc", "source <(command shoal shell init);\n", false),
        (".zshrc", "eval \"$(command shoal shell init)\"\n", false),
    ] {
        let path = home.join(file);
        fs::write(&path, contents).unwrap();
        check_hint(expected, home);
        fs::remove_file(path).unwrap();
    }
    let zdotdir = home.join("zsh-config");
    fs::create_dir(&zdotdir).unwrap();
    fs::write(home.join(".zshrc"), "source <(shoal shell init)\n").unwrap();
    check_hint(true, &zdotdir);
    fs::write(zdotdir.join(".zshrc"), "source <(shoal shell init)\n").unwrap();
    check_hint(false, &zdotdir);
    fs::remove_file(zdotdir.join(".zshrc")).unwrap();
    fs::create_dir(zdotdir.join(".zshrc")).unwrap();
    check_hint(true, &zdotdir);
}

#[test]
fn install_preserves_a_loaded_service_with_another_state_directory() {
    let manager = FakeServiceManager::new();
    let installed = manager
        .command()
        .args(["--json", "daemon", "install"])
        .output()
        .unwrap();
    assert!(installed.status.success(), "{}", printed(&installed));
    let installed: Value = serde_json::from_slice(&installed.stdout).unwrap();
    let definition = Path::new(installed["service_file"].as_str().unwrap());
    let original = fs::read_to_string(definition).unwrap();
    let pid = fs::read_to_string(&manager.pid).unwrap();
    let other_state = manager.root.path().join("other-state");
    let install_other = |active_state: Option<&str>| {
        let mut command = manager.command();
        if let Some(state) = active_state {
            command.env("FAKE_ACTIVE_STATE", state);
        }
        command
            .arg("--state-dir")
            .arg(&other_state)
            .env("SHOAL_TEST_STATE", &other_state)
            .args(["daemon", "install"])
            .output()
            .unwrap()
    };
    // Even non-active systemd states may have a drain or another job pending.
    // Only a confirmed inactive service may switch state directories.
    for state in [
        None,
        Some("activating"),
        Some("deactivating"),
        Some("reloading"),
        Some("failed"),
        Some(""),
    ] {
        let refused = install_other(state);
        assert!(
            !refused.status.success(),
            "{state:?}: {}",
            printed(&refused)
        );
        assert_eq!(fs::read_to_string(definition).unwrap(), original);
        assert_eq!(fs::read_to_string(&manager.pid).unwrap(), pid);
    }
    let status = manager.command().args(["status"]).output().unwrap();
    assert!(status.status.success(), "{}", printed(&status));
    let stopped = manager.command().args(["daemon", "stop"]).output().unwrap();
    assert!(stopped.status.success(), "{}", printed(&stopped));
    let replaced = install_other(None);
    assert!(replaced.status.success(), "{}", printed(&replaced));
    let status = manager
        .command()
        .arg("--state-dir")
        .arg(&other_state)
        .args(["status"])
        .output()
        .unwrap();
    assert!(status.status.success(), "{}", printed(&status));
    let stopped = manager
        .command()
        .arg("--state-dir")
        .arg(&other_state)
        .args(["daemon", "stop"])
        .output()
        .unwrap();
    assert!(stopped.status.success(), "{}", printed(&stopped));
}

struct HeldExecution {
    child: Child,
    root: PathBuf,
    started: PathBuf,
    finish: PathBuf,
    output: PathBuf,
}

impl HeldExecution {
    fn start(root: &Path, workspace: &str, name: &str) -> Self {
        let started = root.join(format!("{name}-started"));
        let finish = root.join(format!("{name}-finish"));
        let output = root.join(format!("{name}-output"));
        let printed = fs::File::create(&output).unwrap();
        let child = command(root)
            .args(["run", "--workspace", workspace, "--", "sh", "-c"])
            .arg("touch \"$1\"; while [ ! -f \"$2\" ]; do sleep 0.05; done")
            .arg("sh")
            .arg(&started)
            .arg(&finish)
            .stdout(printed.try_clone().unwrap())
            .stderr(printed)
            .spawn()
            .unwrap();
        Self {
            child,
            root: root.to_owned(),
            started,
            finish,
            output,
        }
    }

    fn running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    fn wait_started(&mut self) {
        let started = try_wait_for(|| {
            if self.started.exists() {
                Some(true)
            } else {
                (!self.running()).then_some(false)
            }
        });
        let outcome = match started {
            Some(true) => return,
            Some(false) => "exited before it started",
            None => "timed out waiting for execution to start",
        };
        let queue = command(&self.root)
            .args(["--json", "queue"])
            .output()
            .unwrap();
        panic!(
            "{outcome}\nshoal run printed:\n{}\nqueue: {}\ndaemon log:\n{}",
            fs::read_to_string(&self.output).unwrap_or_default(),
            printed(&queue),
            fs::read_to_string(self.root.join("service.log")).unwrap_or_default(),
        );
    }

    fn finish(mut self) {
        fs::write(&self.finish, "").unwrap();
        let status = wait_for("execution to finish", || self.child.try_wait().unwrap());
        assert!(
            status.success(),
            "{}",
            fs::read_to_string(&self.output).unwrap()
        );
    }
}

#[test]
fn install_is_repeatable_and_service_controls_work_with_an_isolated_manager() {
    let manager = FakeServiceManager::new();
    let root = &manager.root;
    let bin = manager.bin.clone();
    let pid_path = manager.pid.clone();
    let run = |args: &[&str]| {
        let output = manager.command().args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    let output: Value =
        serde_json::from_slice(&run(&["--json", "daemon", "install"]).stdout).unwrap();
    let original = fs::read_to_string(&pid_path).unwrap();
    let config = root.path().join(".config/shoal/config.toml");
    assert_eq!(output["config"], config.to_str().unwrap());
    assert_eq!(output["config_created"], true);
    let seeded = fs::read_to_string(&config).unwrap();
    assert!(!config.with_file_name("rules").exists());
    fs::write(&config, "agents.default = 'claude'\n").unwrap();
    let output: Value =
        serde_json::from_slice(&run(&["--json", "daemon", "install"]).stdout).unwrap();
    assert_eq!(output["config_created"], false);
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        "agents.default = 'claude'\n"
    );
    assert_eq!(fs::read_to_string(&pid_path).unwrap(), original);
    let output: Value =
        serde_json::from_slice(&run(&["--json", "config", "reset"]).stdout).unwrap();
    let backup = root.path().join(".config/shoal/config.toml.backup");
    assert_eq!(output["backup"], backup.to_str().unwrap());
    assert_eq!(
        fs::read_to_string(&backup).unwrap(),
        "agents.default = 'claude'\n"
    );
    assert_eq!(fs::read_to_string(&config).unwrap(), seeded);
    fs::write(&config, format!("{seeded}{STUB_AGENT}")).unwrap();
    run(&["config", "reload"]);

    let repo = support::repository_with(root.path(), "repo", &[]);
    run(&["repo", "add", repo.to_str().unwrap()]);
    run(&support::fixture::stub_start(&[
        repo.to_str().unwrap(),
        "--branch",
        "keep-running",
    ]));
    let keep_running = support::daemon_client::space_id(root.path(), "keep-running");
    let usage = || {
        let listed: Value = serde_json::from_slice(&run(&["--json", "list"]).stdout).unwrap();
        let space = (listed.as_array().into_iter().flatten())
            .find(|space| space["id"] == keep_running.as_str())
            .unwrap_or_else(|| panic!("no keep-running space: {listed}"));
        let section = format!("s{}/usage", space["number"]);
        let views = run(&["--json", "view", &section]).stdout;
        support::fixture::shown_section(&serde_json::from_slice(&views).unwrap())
    };
    let mut execution = HeldExecution::start(root.path(), &keep_running, "install");
    execution.wait_started();
    let replacement = bin.join("updated-shoal");
    std::os::unix::fs::symlink(support::shoal_binary(), &replacement).unwrap();
    run(&[
        "daemon",
        "install",
        "--executable",
        replacement.to_str().unwrap(),
    ]);
    assert_eq!(fs::read_to_string(&pid_path).unwrap(), original);
    let preview: Value =
        serde_json::from_slice(&run(&["--json", "daemon", "install", "--dry-run"]).stdout).unwrap();
    let written = fs::read_to_string(preview["path"].as_str().unwrap()).unwrap();
    assert!(written.contains(replacement.to_str().unwrap()), "{written}");
    assert_eq!(usage()["executions"][0]["state"], "running");
    assert!(execution.running());
    execution.finish();

    // Replace only the wire response. Stopping the real managed daemon removes
    // its socket, allowing install to register and start the current binary.
    let socket = root.path().join("state/daemon.sock");
    let hidden_socket = root.path().join("state/managed.sock");
    fs::rename(&socket, &hidden_socket).unwrap();
    {
        let _daemon = IncompatibleDaemon::listen(root.path(), true);
        let output = command(root.path())
            .args(["daemon", "install"])
            .env("PATH", &bin)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert_eq!(fs::read_to_string(&pid_path).unwrap(), original);
    }
    fs::remove_file(&socket).unwrap();
    {
        let _daemon = IncompatibleDaemon::listen(root.path(), false);
        run(&["--json", "daemon", "install"]);
    }
    assert_ne!(fs::read_to_string(&pid_path).unwrap(), original);
    let upgraded = fs::read_to_string(&pid_path).unwrap();
    run(&["daemon", "install"]);
    assert_eq!(fs::read_to_string(&pid_path).unwrap(), upgraded);
    let mut execution = HeldExecution::start(root.path(), &keep_running, "restart");
    execution.wait_started();
    run(&["daemon", "restart"]);
    assert_ne!(fs::read_to_string(&pid_path).unwrap(), upgraded);
    wait_until("execution to reattach", || {
        assert!(execution.running());
        usage()["executions"][0]["state"] == "running"
    });
    execution.finish();
    run(&["daemon", "stop"]);
    run(&["daemon", "stop"]);
    run(&["daemon", "start"]);
    run(&["daemon", "stop"]);
}

#[test]
fn cli_typed_response_errors_preserve_output_and_exit_contracts() {
    for (args, body, expected) in [
        (
            vec!["repo", "add", "/unused-repository"],
            json!({"type": "ok"}),
            "expected Repository, received Ok",
        ),
        (
            vec!["alert", "list", "--follow"],
            json!({"type": "spaces", "data": []}),
            "expected Ok, received Spaces",
        ),
        (
            vec!["alert", "list", "--follow"],
            json!({"type": "error", "data": {"code": "scope_denied", "message": "denied"}}),
            "scope_denied: denied",
        ),
        (
            vec!["--json", "repo", "ls"],
            json!({"type": "error", "data": {"code": "operation_failed", "message": "failed: detail"}}),
            "failed: detail",
        ),
        (
            vec!["repo", "ls"],
            json!({"type": "error", "data": {"code": "not_found", "message": "unknown workspace: gone"}}),
            "unknown workspace: gone",
        ),
        (
            vec![
                "run",
                "--workspace",
                "0b9c3a52-6f4e-4d8a-9c1e-2f7b5d3a1e09",
                "--",
                "true",
            ],
            json!({"type": "error", "data": {"code": "execution_failed", "message": "failed: detail"}}),
            "execution_failed: failed: detail",
        ),
        (
            vec![
                "--json",
                "run",
                "--workspace",
                "0b9c3a52-6f4e-4d8a-9c1e-2f7b5d3a1e09",
                "--",
                "true",
            ],
            json!({"type": "error", "data": {"code": "future_code", "message": "failed: detail"}}),
            "future_code: failed: detail",
        ),
    ] {
        let code = match body["data"]["code"].as_str() {
            None | Some("operation_failed") => "command_failed",
            Some(code) => code,
        }
        .to_owned();
        let root = Home::new();
        let listener = support::fake_daemon::bind_fake_daemon(root.path());
        let daemon = thread::spawn(move || {
            // `run` first lists workspaces to remember the one it runs in.
            loop {
                let stream = support::fake_daemon::accept(&listener);
                let request = support::fake_daemon::answer(stream, |request| {
                    if request["method"].get("list_spaces").is_some() {
                        json!({"type": "spaces", "data": []})
                    } else {
                        body.clone()
                    }
                });
                if request["method"].get("list_spaces").is_none() {
                    break;
                }
            }
        });
        let output = command(root.path()).args(&args).output().unwrap();
        daemon.join().unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.stdout.is_empty(), "{args:?}");
        if args.contains(&"--json") {
            assert_eq!(
                serde_json::from_str::<Value>(&stderr).unwrap(),
                json!({"error": {"code": code, "message": expected}})
            );
        } else {
            assert!(stderr.contains(expected), "{args:?}: {stderr}");
        }
    }
}

#[test]
fn event_cli_preserves_adjacent_frames_and_finishes_an_empty_listing() {
    for count in [0, 205] {
        let root = Home::new();
        let listener = support::fake_daemon::bind_fake_daemon(root.path());
        let daemon = thread::spawn(move || {
            let mut stream = support::fake_daemon::accept(&listener);
            let request =
                support::fake_daemon::read_request(&stream).expect("missing fake daemon request");
            assert_eq!(
                request["method"]["watch_space_events"],
                json!({"since": 0, "follow": false})
            );
            let response = |body| support::fake_daemon::frame(&request, body);
            let mut frames = response(json!({"type": "ok"}));
            for id in 1..=count {
                frames.extend(response(json!({"type": "event_item", "data": {
                    "type": "event", "id": id, "created_at": 0, "kind": "ready",
                    "space_id": "w", "repository_id": "r", "name": "worker",
                    "worktree": {"path": "/work", "branch": "worker"}, "cause": null, "error": null
                }})));
            }
            frames.extend(response(json!({"type": "ok"})));
            stream.write_all(&frames).unwrap();
        });
        let output = command(root.path())
            .args(["internal", "events", "--json", "--since", "0"])
            .output()
            .unwrap();
        daemon.join().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let output = String::from_utf8(output.stdout).unwrap();
        let ids: Vec<_> = output
            .lines()
            .map(|line| {
                serde_json::from_str::<Value>(line).unwrap()["id"]
                    .as_i64()
                    .unwrap()
            })
            .collect();
        assert_eq!(ids, (1..=count).collect::<Vec<_>>());
    }
}

#[test]
fn inbox_reads_untracked_worktrees_failing_syncs_over_several_frames_and_failing_cleanup() {
    let root = Home::new();
    let listener = support::fake_daemon::bind_fake_daemon(root.path());
    let worktree = |n: usize| json!({"repository_id": "repo", "path": format!("/repo/stray-{n}")});
    let sync = |n: usize| json!({"repository_id": format!("repo-{n}"), "failing_since": 1, "error": "offline"});
    let daemon = thread::spawn(move || {
        loop {
            let stream = support::fake_daemon::accept(&listener);
            let request = support::fake_daemon::read_request(&stream).unwrap();
            // Unit methods are a string, the others an object keyed by name.
            let method = match &request["method"] {
                Value::String(name) => name.clone(),
                Value::Object(fields) => fields.keys().next().unwrap().clone(),
                other => panic!("unexpected method {other}"),
            };
            let reply = match method.as_str() {
                "list_spaces_everywhere" => {
                    let frames = [
                        json!({"type": "spaces_everywhere", "data": []}),
                        json!({"type": "ok"}),
                    ]
                    .map(|reply| support::fake_daemon::frame(&request, reply))
                    .concat();
                    (&stream).write_all(&frames).unwrap();
                    continue;
                }
                "list_threads" => {
                    json!({"type": "space_threads", "data": {"threads": [], "omitted": 0}})
                }
                "list_approvals" => json!({"type": "approval_requests", "data": []}),
                "list_demos" => json!({"type": "demos", "data": []}),
                "list_queue" => json!({"type": "queue_entries", "data": []}),
                "saved_summaries" => {
                    let frames = [
                        json!({"type": "saved_summaries", "data": []}),
                        json!({"type": "ok"}),
                    ]
                    .map(|reply| support::fake_daemon::frame(&request, reply))
                    .concat();
                    (&stream).write_all(&frames).unwrap();
                    continue;
                }
                "untracked_worktrees" => {
                    let frames = [
                        json!({"type": "untracked_worktrees", "data": [worktree(0), worktree(1)]}),
                        json!({"type": "untracked_worktrees", "data": [worktree(2)]}),
                        json!({"type": "ok"}),
                    ]
                    .map(|reply| support::fake_daemon::frame(&request, reply))
                    .concat();
                    (&stream).write_all(&frames).unwrap();
                    continue;
                }
                "status" => {
                    let status = json!({
                        "pid": 1,
                        "version": "test",
                        "uptime_secs": 1,
                        "managed": false,
                        "unread_notifications": 0,
                        "cleanup_error": "Automatic cleanup failed",
                        "keep_awake": {"configured": "off"},
                        "work_memory": {"source": "load"},
                    });
                    let reply = json!({"type": "status", "data": status});
                    support::fake_daemon::write_reply(&stream, &request, reply);
                    continue;
                }
                "failing_syncs" => {
                    let frames = [
                        json!({"type": "failing_syncs", "data": [sync(0)]}),
                        json!({"type": "failing_syncs", "data": [sync(1)]}),
                        json!({"type": "ok"}),
                    ]
                    .map(|reply| support::fake_daemon::frame(&request, reply))
                    .concat();
                    (&stream).write_all(&frames).unwrap();
                    break;
                }
                method => panic!("unexpected request {method}"),
            };
            support::fake_daemon::write_reply(&stream, &request, reply);
        }
    });
    let output = command(root.path())
        .args(["--json", "inbox"])
        .output()
        .unwrap();
    daemon.join().unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let items: Value = serde_json::from_slice(&output.stdout).unwrap();
    let items = items.as_array().unwrap();
    let paths: Vec<_> = items
        .iter()
        .filter_map(|item| item["worktree"]["path"].as_str())
        .collect();
    assert_eq!(paths, ["/repo/stray-0", "/repo/stray-1", "/repo/stray-2"]);
    let cleanup: Vec<_> = items
        .iter()
        .filter(|item| item["kind"] == "cleanup")
        .collect();
    assert_eq!(
        cleanup,
        [&json!({"kind": "cleanup", "error": "Automatic cleanup failed"})]
    );
    let failing: Vec<_> = items
        .iter()
        .filter_map(|item| item["sync"]["repository_id"].as_str())
        .collect();
    assert_eq!(failing, ["repo-0", "repo-1"]);
}

#[test]
fn commands_wait_for_an_older_daemon_only_while_it_restarts_with_the_update() {
    let root = Home::new();
    let listener = support::fake_daemon::bind_fake_daemon(root.path());
    let daemon = thread::spawn(move || {
        let mut methods = Vec::new();
        loop {
            let mut stream = support::fake_daemon::accept(&listener);
            let request =
                support::fake_daemon::read_request(&stream).expect("missing fake daemon request");
            methods.push(request["method"].clone());
            let protocol = request["protocol"].as_u64().unwrap();
            let reply = |protocol: u64, body| {
                support::fake_daemon::frame_with_protocol(&request, protocol, body)
            };
            if methods.len() <= 3 {
                let code = match methods.len() {
                    1 => "protocol_mismatch",
                    _ => "updating",
                };
                let refusal = json!({"type": "error", "data": {
                    "code": code,
                    "message": "the daemon speaks an older protocol"
                }});
                stream.write_all(&reply(protocol - 1, refusal)).unwrap();
                continue;
            }
            let ok = reply(protocol, json!({"type": "ok"}));
            stream.write_all(&[ok.clone(), ok].concat()).unwrap();
            return methods;
        }
    });
    let events = || {
        command(root.path())
            .args(["internal", "events", "--json", "--since", "0"])
            .output()
            .unwrap()
    };
    assert!(!events().status.success());
    let output = events();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let methods = daemon.join().unwrap();
    assert_eq!(methods.len(), 4);
    assert!(methods.iter().all(|method| method == &methods[0]));
}

#[test]
fn a_scoped_process_starts_no_daemon_while_none_answers_for_its_permission() {
    let root = Home::new();
    let output = support::cli(root.path())
        .env("SHOAL_SCOPE_TOKEN", "scope")
        .args(["daemon", "start"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", printed(&output));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("daemon permission"), "{stderr}");
}
