use crate::support;

use support::{printed, pty};

use std::{
    io::Read,
    process::{Output, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

// Run short, offline commands with either output stream attached to a terminal.
fn run(args: &[&str], terminal: Option<bool>, env: &[(&str, &str)]) -> (Output, String) {
    run_with_reply(args, terminal, env, None)
}

fn run_with_reply(
    args: &[&str],
    terminal: Option<bool>,
    env: &[(&str, &str)],
    reply: Option<(bool, serde_json::Value)>,
) -> (Output, String) {
    run_with_replies(args, terminal, env, reply.into_iter().collect())
}

fn run_with_replies(
    args: &[&str],
    terminal: Option<bool>,
    env: &[(&str, &str)],
    replies: Vec<(bool, serde_json::Value)>,
) -> (Output, String) {
    let root = support::home::Home::new();
    let (progress, drawn) = mpsc::channel();
    let server = (!replies.is_empty()).then(|| {
        let listener = support::fake_daemon::bind_fake_daemon(root.path());
        thread::spawn(move || {
            for (wait_for_progress, reply) in replies {
                let (stream, _) = listener.accept().unwrap();
                support::fake_daemon::answer(stream, |_| {
                    if wait_for_progress {
                        drawn
                            .recv_timeout(Duration::from_secs(60))
                            .expect("progress was not drawn");
                    }
                    reply
                });
            }
        })
    });
    let mut command = support::cli(root.path());
    command
        .args(args)
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut master = terminal.map(|stdout| {
        let (master, slave) = pty::open();
        if stdout {
            command.stdout(slave);
        } else {
            command.stderr(slave);
        }
        master
    });
    let mut child = command.spawn().unwrap();
    // Read the piped streams while the child runs, so output larger than a
    // pipe's buffer, such as the skill's, never blocks it.
    let stdout = child.stdout.take().map(read_all);
    let stderr = child.stderr.take().map(read_all);
    let mut transcript = String::new();
    if support::wait::try_wait_for(|| {
        if let Some(master) = &mut master {
            drain(master, &mut transcript);
            if transcript.contains("s)") {
                let _ = progress.send(());
            }
        }
        child.try_wait().unwrap()
    })
    .is_none()
    {
        let _ = child.kill();
        let _ = child.wait();
        panic!("output command stalled:\n{transcript}");
    }
    let output = Output {
        status: child.wait().unwrap(),
        stdout: stdout.map_or_else(Vec::new, |reader| reader.join().unwrap()),
        stderr: stderr.map_or_else(Vec::new, |reader| reader.join().unwrap()),
    };
    if let Some(server) = server {
        server.join().unwrap();
    }
    // Keep the slave open while draining: macOS can discard unread data on close.
    if let Some(master) = &mut master {
        drain(master, &mut transcript);
    }
    (output, transcript)
}

fn read_all(mut stream: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut read = Vec::new();
        stream.read_to_end(&mut read).unwrap();
        read
    })
}

fn drain(master: &mut std::fs::File, transcript: &mut String) {
    match master.read_to_string(transcript) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        Err(error) => panic!("read terminal: {error}"),
    }
}

#[test]
fn root_help_entry_points_are_grouped_and_subcommand_help_stays_specific() {
    let root = tempfile::tempdir().unwrap();
    let mut outputs = Vec::new();
    for args in [vec![], vec!["-h"], vec!["--help"]] {
        let output = support::cli(root.path())
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        assert!(output.stderr.is_empty(), "{}", printed(&output));
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(help.contains("Workspaces:\n"), "{help}");
        assert!(!help.contains('\x1b'), "{help}");
        outputs.push(help);
    }
    assert!(outputs.windows(2).all(|pair| pair[0] == pair[1]));
    let output = support::cli(root.path())
        .args(["cd", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(!help.contains("Workspaces:\n"), "{help}");
    assert!(!root.path().join("state").exists());
}

// Agents without network access read the options from the binary itself.
/// `--help` prints the usage of every command without contacting a daemon:
/// it leaves the state directory as it found it, without a socket.
#[test]
fn help_of_every_command_needs_no_daemon() {
    let root = support::home::Home::new();
    let state = root.path().join("state");
    std::fs::create_dir(&state).unwrap();
    let mut pending = vec![Vec::<String>::new()];
    let mut shown = 0;
    while let Some(path) = pending.pop() {
        let output = support::cli(root.path())
            .args(&path)
            .arg("--help")
            .output()
            .unwrap();
        assert!(output.status.success(), "{path:?}: {}", printed(&output));
        let help = String::from_utf8(output.stdout).unwrap();
        for name in subcommands(&help) {
            pending.push(path.iter().cloned().chain([name]).collect());
        }
        shown += 1;
    }
    assert!(shown > 100, "only {shown} commands were found");
    assert_eq!(std::fs::read_dir(&state).unwrap().count(), 0);
}

/// The subcommands `help` lists: the name of each entry, which its
/// description follows in a column, in a section other than arguments and
/// options. Examples are not entries.
fn subcommands(help: &str) -> Vec<String> {
    let mut listed = Vec::new();
    let mut commands = false;
    for line in help.lines() {
        if !line.starts_with(' ') && line.ends_with(':') {
            commands = !matches!(line, "Arguments:" | "Options:");
        } else if commands
            && let Some(entry) = line.strip_prefix("  ")
            && entry.starts_with(|c: char| c.is_ascii_lowercase())
        {
            let (name, description) = entry.split_once(' ').unwrap_or((entry, ""));
            if description.is_empty() || description.starts_with(' ') {
                listed.push(name.to_owned());
            }
        }
    }
    listed
}

// A reader that has already gone, like `head` after its lines, ends text,
// JSON and help output with the status a shell reports for SIGPIPE.
#[test]
fn a_closed_stdout_ends_commands_quietly() {
    let root = tempfile::tempdir().unwrap();
    for args in [
        vec!["skill"],
        vec!["--json", "skill"],
        vec!["--help"],
        vec!["--version"],
    ] {
        let output = support::close_stdout(&mut support::cli(root.path()))
            .args(&args)
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(141),
            "{args:?}: {}",
            printed(&output)
        );
        assert!(output.stderr.is_empty(), "{args:?}: {}", printed(&output));
    }
}

// Output without a final newline stays buffered until the command exits.
#[test]
fn a_closed_stdout_ends_unterminated_output_quietly() {
    let root = tempfile::tempdir().unwrap();
    let local = root.path().join("config.toml");
    std::fs::write(&local, "terminal.focus=true").unwrap();
    let listener = support::fake_daemon::bind_fake_daemon(root.path());
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        support::fake_daemon::answer(
            stream,
            |_| serde_json::json!({"type": "local_config_path", "data": local}),
        );
    });
    let output = support::close_stdout(&mut support::cli(root.path()))
        .args(["repo", "config", "/test"])
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    server.join().unwrap();
    assert_eq!(output.status.code(), Some(141), "{}", printed(&output));
    assert!(output.stderr.is_empty(), "{}", printed(&output));
}

#[test]
fn repository_progress_respects_output_mode_and_clears_before_errors() {
    let success = serde_json::json!({
        "type": "repository",
        "data": {"id": "test", "number": 1, "path": "/test", "source": "/test", "last_used": 0, "workspaces_dir": "/shoal/test"}
    });
    let repositories = serde_json::json!({
        "type": "repositories",
        "data": [success["data"].clone()]
    });
    for (terminal, json, env, visible) in [
        (Some(false), false, vec![], true),
        (Some(false), false, vec![("NO_COLOR", "1")], true),
        (Some(false), true, vec![], false),
        (Some(false), false, vec![("TERM", "dumb")], false),
        (Some(true), false, vec![], false),
        (None, false, vec![], false),
    ] {
        let mut args = vec!["repo", "add", "/test"];
        if json {
            args.insert(0, "--json");
        }
        let (output, text) =
            run_with_reply(&args, terminal, &env, Some((visible, success.clone())));
        assert!(output.status.success(), "{} {text:?}", printed(&output));
        assert_eq!(text.contains("Registering repository"), visible, "{text:?}");
        assert!(
            !output.stdout.contains(&b'\r'),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(output.stderr.is_empty());
        if visible {
            assert!(text.ends_with(" \r"), "{text:?}");
        }
        if json {
            assert!(text.is_empty());
            let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(value["id"], "test");
        }
    }
    let (output, text) = run_with_replies(
        &["repo", "rm", "/test", "--yes"],
        Some(false),
        &[("NO_COLOR", "1")],
        vec![
            (false, repositories),
            (
                true,
                serde_json::json!({
                    "type": "error", "data": {"code": "test", "message": "removal failed"}
                }),
            ),
        ],
    );
    assert!(!output.status.success());
    assert!(text.contains(" \rerror: test: removal failed"), "{text:?}");
}

#[test]
fn install_progress_clears_on_failure_and_leaves_json_and_preview_clean() {
    for json in [false, true] {
        let args = if json {
            vec!["--json", "daemon", "install"]
        } else {
            vec!["daemon", "install"]
        };
        let (output, text) = run_with_reply(
            &args,
            Some(false),
            &[("NO_COLOR", "1")],
            Some((
                !json,
                serde_json::json!({
                    "type": "error", "data": {"code": "test", "message": "status failed"}
                }),
            )),
        );
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        if json {
            let value: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(value["error"]["message"], "test: status failed");
        } else {
            assert!(text.contains(" \rerror: test: status failed"), "{text:?}");
        }
    }
    let (output, text) = run(&["daemon", "install", "--dry-run"], Some(false), &[]);
    assert!(output.status.success());
    assert!(text.is_empty());
}

#[test]
fn terminal_styles_respect_redirection_json_and_environment() {
    for (args, stdout) in [(vec!["status"], true), (vec!["cd", "-"], false)] {
        let (output, text) = run(&args, Some(stdout), &[]);
        assert!(!output.status.success());
        assert!(
            text.contains('\x1b'),
            "args={args:?} text={text:?} output={}",
            printed(&output)
        );
        let (piped, _) = run(&args, Some(!stdout), &[]);
        let bytes = if stdout { piped.stdout } else { piped.stderr };
        assert!(
            !bytes.contains(&0x1b),
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        assert!(!bytes.is_empty());
        for opt_out in [("NO_COLOR", "1"), ("TERM", "dumb")] {
            let (_, text) = run(&args, Some(stdout), &[opt_out]);
            assert!(!text.contains('\x1b'), "{text:?}");
        }
        let mut json_args = vec!["--json"];
        json_args.extend(args);
        let (_, text) = run(&json_args, Some(stdout), &[]);
        assert!(!text.contains('\x1b'), "{text}");
        serde_json::from_str::<serde_json::Value>(&text).unwrap();
    }
    let (_, script) = run(&["shell", "init"], Some(true), &[]);
    assert!(!script.is_empty() && !script.contains('\x1b'), "{script}");
}

#[test]
fn shoal_output_selects_the_format_of_results_and_errors() {
    let added = serde_json::json!({
        "type": "repository",
        "data": {"id": "test", "number": 1, "path": "/test", "source": "/test", "last_used": 0, "workspaces_dir": "/shoal/test"}
    });
    let json = [("SHOAL_OUTPUT", "json")];
    let (output, _) = run_with_reply(
        &["repo", "add", "/test"],
        None,
        &json,
        Some((false, added.clone())),
    );
    assert!(output.status.success(), "{}", printed(&output));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["id"], "test");
    let (output, _) = run_with_reply(
        &["--text", "repo", "add", "/test"],
        None,
        &json,
        Some((false, added)),
    );
    assert!(output.status.success(), "{}", printed(&output));
    assert!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).is_err(),
        "{}",
        printed(&output)
    );

    let (output, _) = run(&["repo", "ls"], None, &[("SHOAL_OUTPUT", "yaml")]);
    assert_eq!(output.status.code(), Some(2), "{}", printed(&output));
    assert!(output.stdout.is_empty());
    let (output, _) = run(&["--json", "skill"], None, &[("SHOAL_OUTPUT", "yaml")]);
    assert!(output.status.success(), "{}", printed(&output));
}

/// A human on stdin and stderr is not asked to confirm under `SHOAL_OUTPUT=json`,
/// which fails in JSON instead of confirming.
#[test]
fn shoal_output_json_refuses_to_prompt_on_a_terminal() {
    let root = support::home::Home::new();
    let listener = support::fake_daemon::bind_fake_daemon(root.path());
    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        support::fake_daemon::answer(stream, |_| {
            serde_json::json!({
                "type": "repositories",
                "data": [{"id": "test", "number": 1, "path": "/test", "source": "/test", "last_used": 0, "workspaces_dir": "/shoal/test"}]
            })
        });
    });
    let (mut master, slave) = pty::open();
    let mut child = support::cli(root.path())
        .args(["repo", "rm", "/test"])
        .env("SHOAL_OUTPUT", "json")
        .stdin(slave.try_clone().unwrap())
        .stdout(Stdio::piped())
        .stderr(slave.try_clone().unwrap())
        .spawn()
        .unwrap();
    let mut transcript = String::new();
    if support::wait::try_wait_for(|| {
        drain(&mut master, &mut transcript);
        child.try_wait().unwrap()
    })
    .is_none()
    {
        let _ = child.kill();
        let _ = child.wait();
        panic!("removal prompted:\n{transcript}");
    }
    let output = child.wait_with_output().unwrap();
    server.join().unwrap();
    drain(&mut master, &mut transcript);
    drop(slave);
    assert_eq!(output.status.code(), Some(1), "{transcript}");
    assert!(output.stdout.is_empty());
    let error: serde_json::Value = serde_json::from_str(transcript.trim()).unwrap();
    assert_eq!(error["error"]["code"], "command_failed");
    let message = error["error"]["message"].as_str().unwrap();
    assert!(message.contains("pass --yes"), "{message}");
}

/// A Rust program that runs `shoal --json` parses its output, and its
/// failures, with the library's types.
#[test]
fn a_program_reads_json_output_with_the_librarys_types() {
    use shoal_client::output::{daemon::Status, error::CommandError, skill::Skill};
    use shoal_protocol::model::Repository;
    let added = serde_json::json!({
        "type": "repository",
        "data": {"id": "test", "number": 1, "path": "/test", "source": "/test", "last_used": 0, "workspaces_dir": "/shoal/test"}
    });
    let (output, _) = run_with_reply(
        &["--json", "repo", "add", "/test"],
        None,
        &[],
        Some((false, added)),
    );
    assert!(output.status.success(), "{}", printed(&output));
    let repository: Repository = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(repository.id, "test");

    let (output, _) = run(&["--json", "skill"], None, &[]);
    let skill: Skill = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(skill.name, "shoal");

    let (output, _) = run(&["--json", "status"], None, &[]);
    let status: Status = serde_json::from_slice(&output.stdout).unwrap();
    assert!(!status.running && status.daemon.is_none());

    let refused = serde_json::json!({
        "type": "error",
        "data": {"code": "scope_denied", "message": "outside the workspace"}
    });
    let (output, _) = run_with_reply(&["--json", "repo", "ls"], None, &[], Some((false, refused)));
    assert!(!output.status.success(), "{}", printed(&output));
    let failed: CommandError = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(failed.error.code, "scope_denied");
}

#[test]
fn status_shows_a_busy_daemon_s_own_status_when_it_refuses_the_space_lookup() {
    let status = serde_json::json!({"type": "status", "data": {
        "pid": 7, "version": "test", "uptime_secs": 1, "managed": false,
        "unread_notifications": 0, "keep_awake": {"configured": "off"},
        "work_memory": {"source": "load"}}});
    let busy = serde_json::json!({"type": "error", "data": {
        "code": "operation_failed", "message": "the daemon is busy"}});
    let (output, _) = run_with_replies(
        &["--json", "status"],
        None,
        &[],
        vec![(false, status.clone()), (false, busy), (false, status)],
    );
    assert!(output.status.success(), "{}", printed(&output));
    let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(shown["daemon"]["pid"], 7, "{shown}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("the daemon is busy"),
        "{}",
        printed(&output)
    );
}
