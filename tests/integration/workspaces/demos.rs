#[cfg(target_os = "macos")]
use super::simulators::SIM_CONFIG;
use super::*;
use rustix::process::{Pid, Signal};

#[test]
fn failed_demo_handoffs_close_the_unchanged_session() -> anyhow::Result<()> {
    failed_demo_handoffs_only_close_the_original_known_session("same")
}

#[test]
fn failed_demo_handoffs_keep_a_session_with_another_pid() -> anyhow::Result<()> {
    failed_demo_handoffs_only_close_the_original_known_session("pid")
}

#[test]
fn failed_demo_handoffs_keep_a_session_created_again() -> anyhow::Result<()> {
    failed_demo_handoffs_only_close_the_original_known_session("created")
}

#[test]
fn failed_demo_handoffs_leave_a_session_that_is_gone() -> anyhow::Result<()> {
    failed_demo_handoffs_only_close_the_original_known_session("gone")
}

#[test]
fn failed_demo_handoffs_keep_a_session_of_unknown_creation() -> anyhow::Result<()> {
    failed_demo_handoffs_only_close_the_original_known_session("unknown")
}

fn failed_demo_handoffs_only_close_the_original_known_session(after: &str) -> anyhow::Result<()> {
    for stage in ["set", "send"] {
        let fixture = Fixture::new();
        fixture.add("failed");
        let home = fixture.root.path();
        install_test_script(
            home.join("bin/zmx"),
            include_str!("../../fixtures/zmx_handoff.py"),
        );
        fs::write(home.join("handoff-fail"), stage)?;
        fs::write(home.join("handoff-after"), after)?;
        let output = fixture
            .command()
            .args([
                "demo",
                "start",
                "--workspace",
                &fixture.id("failed"),
                "--",
                "true",
            ])
            .output()?;
        assert!(
            !output.status.success(),
            "{stage}/{after}: {}",
            printed(&output)
        );
        let calls: Vec<Vec<String>> = fs::read_to_string(home.join("handoff-calls.jsonl"))?
            .lines()
            .map(serde_json::from_str)
            .collect::<serde_json::Result<_>>()?;
        let killed = calls
            .iter()
            .any(|call| call.first().is_some_and(|command| command == "kill"));
        assert_eq!(killed, after == "same", "{stage}/{after}: {calls:?}");
        assert_eq!(
            home.join("handoff-session.json").exists(),
            !matches!(after, "same" | "gone")
        );
    }
    Ok(())
}

#[test]
fn demos_restart_until_stopped_and_show_their_screen() {
    let fixture = Fixture::with_config(Some("[cleanup.done]\nenabled = false\n"));
    let workspace = fixture.add("tried");
    let runs = Path::new(workspace["path"].as_str().unwrap()).join("runs");
    let path = demo_path(&fixture);
    let demo = |args: &[&str]| {
        let output = fixture
            .command()
            .env("PATH", &path)
            // As Shoal sets it for the agents it launches.
            .env("SHOAL_OUTPUT", "json")
            .arg("--json")
            .arg("demo")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let started = demo(&[
        "start",
        "--workspace",
        &fixture.id("tried"),
        "--",
        "sh",
        "-c",
        "echo run >> runs; echo \"output ${SHOAL_OUTPUT:-unset}\"; echo failing; exit 3",
    ]);
    assert_eq!(started["name"], "demo");
    assert_eq!(started["workspace"], "tried");
    wait_until("the demo to restart", || {
        fs::read_to_string(&runs).is_ok_and(|text| text.lines().count() >= 2)
    });
    let listing = demo(&["ls", "--workspace", &fixture.id("tried")]);
    assert_eq!(listing["running"].as_array().unwrap().len(), 1);
    let inbox = fixture.ok(&["inbox"]);
    let demos: Vec<_> = inbox
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "demo")
        .collect();
    assert_eq!(demos.len(), 1, "{inbox}");
    assert_eq!(demos[0]["demo"]["name"], "demo");
    let screen = demo(&["screen", "demo", "--workspace", &fixture.id("tried")]);
    let text = screen["screen"].as_str().unwrap();
    assert!(text.contains("failing"), "{text}");
    assert!(text.contains("output unset"), "{text}");
    let replaced = demo(&[
        "start",
        "--workspace",
        &fixture.id("tried"),
        "--",
        "sh",
        "-c",
        "echo replaced; exec sleep 600",
    ]);
    assert_ne!(replaced["execution_id"], started["execution_id"]);
    let listing = demo(&["ls", "--workspace", &fixture.id("tried")]);
    assert_eq!(listing["running"].as_array().unwrap().len(), 1);
    assert_eq!(
        listing["running"][0]["execution_id"],
        replaced["execution_id"]
    );
    fixture.ok(&["done", &fixture.id("tried"), "--keep-demos"]);
    let listing = demo(&["ls", "--workspace", &fixture.id("tried")]);
    assert_eq!(listing["running"].as_array().unwrap().len(), 1);

    demo(&["stop", "demo", "--workspace", &fixture.id("tried")]);
    wait_until("the demo to stop", || {
        demo(&["ls", "--workspace", &fixture.id("tried")])["running"]
            .as_array()
            .unwrap()
            .is_empty()
    });
    assert!(
        !fixture
            .command()
            .args([
                "demo",
                &fixture.id("screen"),
                "demo",
                "--workspace",
                &fixture.id("tried")
            ])
            .output()
            .unwrap()
            .status
            .success()
    );
}

pub(crate) fn demo(fixture: &Fixture, args: &[&str]) -> Value {
    let output = fixture
        .command()
        .env("PATH", demo_path(fixture))
        .arg("--json")
        .arg("demo")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn demo_path(fixture: &Fixture) -> String {
    let bin = fixture.root.path().join("bin");
    let zmx = bin.join("zmx");
    if !zmx.exists() {
        install_test_script(zmx, PASSTHROUGH_ZMX);
    }
    fixture.restricted_path(&bin)
}

fn start_preset_demo(fixture: &Fixture, name: &str, preset: &str, variable: &str) -> Value {
    let script = format!("echo ${variable} > {name}.env; exec sleep 600");
    demo(
        fixture,
        &[
            "start",
            name,
            "--preset",
            preset,
            "--workspace",
            &fixture.id("tried"),
            "--",
            "sh",
            "-c",
            &script,
        ],
    )
}

fn finish_preset_demo(fixture: &Fixture, workspace: &Value, name: &str, value: &str) {
    let written = Path::new(workspace["path"].as_str().unwrap()).join(format!("{name}.env"));
    wait_until("the demo to receive its variable", || {
        fs::read_to_string(&written).is_ok_and(|text| text.trim() == value)
    });
    fixture.ok(&["done", &fixture.id("tried")]);
    wait_until("the demos to stop", || {
        demo(fixture, &["ls", "--workspace", &fixture.id("tried")])["running"]
            .as_array()
            .unwrap()
            .is_empty()
    });
}

#[test]
fn web_demos_reserve_a_port_and_pass_it_as_port() {
    let fixture = Fixture::with_config(Some("[cleanup.done]\nenabled = false\n"));
    let workspace = fixture.add("tried");
    fixture.ok(&[
        "acquire",
        "port",
        &fixture.id("other"),
        "--space",
        &fixture.id("tried"),
        "--env",
        "PORT",
    ]);
    let web = start_preset_demo(&fixture, "site", "web", "PORT");
    let port = web["environment"]["PORT"].as_str().unwrap().to_owned();
    let leases = fixture.ok(&["leases", "port", "--space", &fixture.id("tried")]);
    assert!(
        leases.to_string().contains(&format!("\"port\":{port}")),
        "{leases}"
    );
    finish_preset_demo(&fixture, &workspace, "site", &port);
}

#[cfg(target_os = "macos")]
#[test]
fn simulator_demos_share_the_workspace_simulator() {
    let config = format!("{SIM_CONFIG}[cleanup.done]\nenabled = false\n");
    let fixture = Fixture::with_tools(Some(&config), true);
    let workspace = fixture.add("tried");
    let app = start_preset_demo(&fixture, "app", "simulator", "SHOAL_SIM_UDID");
    let udid = app["environment"]["SHOAL_SIM_UDID"]
        .as_str()
        .unwrap()
        .to_owned();
    let leases =
        || fixture.ok(&["leases", "sim", "--space", &fixture.id("tried")])["simulators"].clone();
    assert_eq!(leases()[0]["udid"], udid);
    let widget = start_preset_demo(&fixture, "widget", "simulator", "SHOAL_SIM_UDID");
    assert_eq!(widget["environment"]["SHOAL_SIM_UDID"], udid);
    finish_preset_demo(&fixture, &workspace, "widget", &udid);
    assert_eq!(leases()[0]["workspace_id"], workspace["id"]);
}

#[test]
fn a_demo_outlives_the_command_that_started_it() {
    let fixture = Fixture::new();
    fixture.add("tried");
    let binary = support::shoal_binary();
    let output = fixture
        .command()
        .env("PATH", demo_path(&fixture))
        .args([
            "run",
            "--workspace",
            &fixture.id("tried"),
            "--",
            binary,
            "--json",
            "demo",
            "start",
        ])
        .args(["--", "sh", "-c", "exec sleep 600"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Its completion scan finds none of its processes in the demo, so the
    // command finishes and the demo keeps running.
    wait_until("the starting command to finish", || {
        fixture.section(&fixture.id("tried"), "usage")["executions"]
            .as_array()
            .unwrap()
            .len()
            == 1
    });
    let executions = fixture.section(&fixture.id("tried"), "usage")["executions"].clone();
    assert_eq!(executions[0]["state"], "running", "{executions}");
    assert_eq!(
        demo(&fixture, &["ls", "--workspace", &fixture.id("tried")])["running"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    demo(&fixture, &["stop", "--workspace", &fixture.id("tried")]);
    wait_until("the demo to stop", || {
        demo(&fixture, &["ls", "--workspace", &fixture.id("tried")])["running"]
            .as_array()
            .unwrap()
            .is_empty()
    });
}

#[test]
fn demos_refuse_cleared_scopes_and_commands_that_cannot_run() {
    let fixture = Fixture::new();
    fixture.add("tried");
    fixture.add("other");
    demo(
        &fixture,
        &[
            "start",
            "--workspace",
            &fixture.id("other"),
            "--",
            "sh",
            "-c",
            "echo hello; exec sleep 600",
        ],
    );
    wait_until("the demo to print", || {
        demo(
            &fixture,
            &["screen", "demo", "--workspace", &fixture.id("other")],
        )["screen"]
            .as_str()
            .is_some_and(|text| text.contains("hello"))
    });
    for args in [
        vec!["demo", "stop", "Bad"],
        vec!["demo", &fixture.id("screen"), "Bad"],
        vec!["demo", &fixture.id("send"), "Bad", "q"],
    ] {
        let refused = fixture.run(&args);
        assert!(!refused.status.success(), "{args:?}");
    }
    let binary = support::shoal_binary();
    let refused = fixture.run(&[
        "run",
        "--workspace",
        &fixture.id("tried"),
        "--",
        "env",
        "-u",
        "SHOAL_SCOPE_TOKEN",
        binary,
        "demo",
        "stop",
        "--workspace",
        &fixture.id("other"),
    ]);
    assert!(!refused.status.success());
    assert_eq!(
        demo(&fixture, &["ls", "--workspace", &fixture.id("other")])["running"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    fixture.ok(&["rm", "--wait", &fixture.id("other"), "--yes"]);

    let missing = fixture.run(&[
        "demo",
        "start",
        "--workspace",
        &fixture.id("tried"),
        "--",
        "/nonexistent/program",
    ]);
    assert!(!missing.status.success());
    assert!(
        demo(&fixture, &["ls", "--workspace", &fixture.id("tried")])["running"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_demo_start_without_a_terminal_host_fails_and_records_no_demo() {
    let mut fixture = Fixture::new();
    fixture.add("tried");
    // zmx, the default host, is missing from the PATH of the daemon, whose
    // worker places the demo.
    let bin = fixture.root.path().join("bin");
    let path = fixture.restricted_path(&bin);
    fixture.restart_with_env(&[("PATH", &path)]);
    let output = fixture
        .command()
        .args(["demo", "start", "--workspace", &fixture.id("tried")])
        .args(["--", "sh", "-c", "exec sleep 600"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("zmx"), "{error}");
    assert!(
        demo(&fixture, &["ls", "--workspace", &fixture.id("tried")])["running"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

/// Shoal stops neither group when the fixture kills the daemon, so a test
/// that ends early kills them here.
struct DemoProcesses {
    groups: [Pid; 2],
    ended: bool,
}

impl DemoProcesses {
    fn of(fixture: &Fixture, workspace: &str) -> Self {
        let execution = wait_registered_execution(fixture, workspace);
        let group = |process: &str| {
            let pid = support::pid(execution[process]["pid"].as_u64().unwrap() as u32);
            rustix::process::getpgid(Some(pid)).unwrap()
        };
        Self {
            groups: [group("wrapper"), group("child")],
            ended: false,
        }
    }

    fn await_end(&mut self) {
        wait_until("the demo's processes to exit", || {
            !(self.groups.iter()).any(|group| process_running(group.as_raw_pid() as u32))
        });
        self.ended = true;
    }
}

impl Drop for DemoProcesses {
    fn drop(&mut self) {
        if !self.ended {
            for group in self.groups {
                let _ = rustix::process::kill_process_group(group, Signal::KILL);
            }
        }
    }
}

#[test]
fn a_demo_opener_leaves_the_terminal_as_it_found_it() {
    let fixture = Fixture::new();
    fixture.add("tried");
    demo(
        &fixture,
        &[
            "start",
            "site",
            "--workspace",
            &fixture.id("tried"),
            "--opener",
            "stty -echo",
            "--",
            "sh",
            "-c",
            "exec sleep 600",
        ],
    );
    let mut processes = DemoProcesses::of(&fixture, "tried");
    drive_in_terminal(
        &fixture,
        r#"
def terminal_settings():
    settings = termios.tcgetattr(0)
    settings[3] &= ~getattr(termios, 'PENDIN', 0)
    return settings
before = terminal_settings()
group = os.tcgetpgrp(0)
opened = subprocess.run([binary, 'demo', 'open', 'site', '--workspace', workspace], timeout=30)
assert opened.returncode == 0, opened.returncode
assert os.tcgetpgrp(0) == group, 'foreground group was not restored'
assert terminal_settings() == before, (before, terminal_settings())
"#,
    );
    demo(&fixture, &["stop", "--workspace", &fixture.id("tried")]);
    processes.await_end();
}

#[test]
fn a_start_prints_a_working_open_command_and_opens_only_with_open() {
    let fixture = Fixture::new();
    let workspace = fixture.add("tried");
    let opens = Path::new(workspace["path"].as_str().unwrap()).join("opens");
    // Installs the zmx that places the demos the driver starts.
    demo_path(&fixture);
    drive_in_terminal(
        &fixture,
        r#"
def start(*args):
    command = [binary, 'demo', 'start', '--workspace', workspace, *args]
    return subprocess.run(command, timeout=60, stdout=subprocess.PIPE, text=True)
running = ('--', 'sh', '-c', 'exec sleep 600')
plain = start('site', '--opener', 'echo plain >> opens', *running)
assert plain.returncode == 0, plain
printed = plain.stdout.split('open it with ')[1].split()
assert printed[0] == 'shoal', printed
assert subprocess.run([binary, *printed[1:]], timeout=30).returncode == 0, printed
assert start('site', '--open', '--opener', 'echo opened >> opens', *running).returncode == 0
failed = start('broken', '--open', '--opener', 'echo broken >> opens', '--', '/nonexistent/program')
assert failed.returncode != 0, failed
"#,
    );
    assert_eq!(fs::read_to_string(&opens).unwrap(), "plain\nopened\n");
    demo(&fixture, &["stop", "--workspace", &fixture.id("tried")]);
}

/// Run the Python `script` as the session leader of a new terminal, with
/// `binary` and `workspace` set to Shoal and the workspace `tried`, and
/// require it to succeed.
fn drive_in_terminal(fixture: &Fixture, script: &str) {
    let prelude = "import fcntl, os, subprocess, sys, termios\n\
                   binary, workspace = sys.argv[1:]\n\
                   os.setsid()\n\
                   fcntl.ioctl(0, termios.TIOCSCTTY, 0)\n";
    let (mut master, slave) = pty::open();
    let mut driver = support::isolated(fixture.root.path(), "python3");
    let mut child = driver
        .env("TERM", "xterm-256color")
        .args(["-c", &format!("{prelude}{script}")])
        .args([support::shoal_binary(), &fixture.id("tried")])
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave.try_clone().unwrap())
        .spawn()
        .unwrap();
    use std::io::Read;
    let mut transcript = String::new();
    // Drain while the driver runs: closing a PTY can wait for unread output.
    let finished = try_wait_for(|| {
        let _ = master.read_to_string(&mut transcript);
        child.try_wait().unwrap()
    });
    if finished.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        panic!("terminal driver hung:\n{transcript}");
    }
    drop(slave);
    let _ = master.read_to_string(&mut transcript);
    assert!(finished.unwrap().success(), "{transcript}");
}
