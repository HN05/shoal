use rustix::process::{Pid, Signal};
use std::{
    fs,
    io::{Read as _, Write as _},
    process::Stdio,
};

use shoal_client::{attaching::attach, places::record_owned_place};
use shoal_protocol::{
    attaching::{FromSession, Terminal, TerminalSize, Viewer},
    sessions::{HostName, Origin},
    space_names::SpaceSelector,
};

use super::{
    directory::{join, listed, machine, workspace},
    following::app,
    support::{
        fixture::Base,
        install_test_script, printed,
        prompt::{self, AnswerOptions},
        pty, queued_entries,
        wait::wait_for,
        zmx::PASSTHROUGH_ZMX,
    },
};

/// The agent outlives a SIGKILL of the returned process only until its next
/// look at its parent.
fn laptop_agent(hub: &Base) -> (Base, String, std::process::Child) {
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, hub, "laptop");
    let bin = laptop.root.path().join("bin");
    install_test_script(bin.join("zmx"), PASSTHROUGH_ZMX);
    install_test_script(
        bin.join("claude"),
        "#!/bin/sh\ntrap 'exit 0' TERM\nwhile kill -0 \"$PPID\" 2>/dev/null; do sleep 1; done\n",
    );
    crate::support::zmx::prepare_ownership_lock(laptop.root.path());
    let space = workspace(&laptop, "attached");
    fs::write(
        laptop.root.path().join("zmx-sessions"),
        format!("  name=persist\tpid=1\tclients=0\tshoal.workspace={space}\n"),
    )
    .unwrap();
    let agent = laptop
        .command()
        .env("ZMX_SESSION", "persist")
        .args([
            "start", "--in", &space, "--here", "--now", "--agent", "claude",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for("the agent listed in its session", || {
        let agents = laptop.request(serde_json::json!("list_agents"));
        let agents = agents["data"].as_array().cloned().unwrap_or_default();
        agents
            .iter()
            .any(|agent| {
                agent["space_id"] == space.as_str() && agent["origin"]["place"] == "persist"
            })
            .then_some(())
    });
    listed(hub, &space, &laptop_id);
    (laptop, space, agent)
}

fn viewer() -> Viewer {
    Viewer {
        terminal: Terminal {
            size: Some(TerminalSize {
                rows: 24,
                columns: 80,
            }),
            ..Terminal::default()
        },
        ..Viewer::default()
    }
}

#[test]
fn a_device_attaches_to_an_agent_s_session_on_another_machine() {
    let hub = machine(true, "app");
    let (laptop, space, mut agent) = laptop_agent(&hub);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (session, screen, left, code) = runtime.block_on(async {
        let (mut frames, _keys) = attach(
            &app(&hub),
            SpaceSelector::id(&space.as_str().into()),
            viewer(),
        )
        .await
        .unwrap();
        let (mut session, mut screen, mut left) = (None, Vec::new(), None);
        loop {
            match frames
                .next()
                .await
                .unwrap()
                .expect("the attach's exit code")
            {
                FromSession::Session(chosen) => session = Some(chosen.name),
                FromSession::Conversation => {
                    panic!("an attach to a terminal session showed a conversation")
                }
                FromSession::Screen(bytes) => screen.extend(bytes),
                FromSession::Left(open) => left = Some(open),
                FromSession::Moved(machine) => panic!("the space moved to {machine}"),
                FromSession::Exited(code) => return (session, screen, left, code),
            }
        }
    });
    let screen = String::from_utf8_lossy(&screen);
    assert_eq!(code, 0, "{screen}");
    assert_eq!(session.as_deref(), Some("persist"), "{screen}");
    let calls = fs::read_to_string(laptop.root.path().join("zmx-calls")).unwrap();
    assert!(calls.contains(r#"["attach", "persist"]"#), "{calls}");
    assert!(screen.contains("shoal attach"), "{screen}");
    assert_eq!(left, Some(true), "{screen}");
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn shoal_attach_shows_an_agent_s_session_on_another_machine_in_this_terminal() {
    let hub = machine(true, "app");
    let (laptop, space, mut agent) = laptop_agent(&hub);
    let options = AnswerOptions {
        controlling_terminal: true,
        kill_on_timeout: true,
        terminal_stdout: true,
    };
    let (output, transcript) = prompt::answer(hub.command().args(["attach", &space]), "", options);
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    assert!(transcript.contains("shoal attach"), "{transcript}");
    let calls = fs::read_to_string(laptop.root.path().join("zmx-calls")).unwrap();
    assert!(calls.contains(r#"["attach", "persist"]"#), "{calls}");
    agent.kill().unwrap();
    agent.wait().unwrap();
}

fn attach_from(hub: &Base, target: &str) -> (std::process::Output, String) {
    let options = AnswerOptions {
        controlling_terminal: true,
        kill_on_timeout: true,
        terminal_stdout: true,
    };
    prompt::answer(hub.command().args(["attach", target]), "", options)
}

#[test]
fn attach_previous_returns_to_a_session_left_running_on_another_machine() {
    let hub = machine(true, "app");
    let (laptop, space, mut agent) = laptop_agent(&hub);
    let sessions = laptop.root.path().join("zmx-sessions");
    let listed = fs::read_to_string(&sessions).unwrap();
    fs::write(laptop.root.path().join("zmx-attach-ends-session"), "").unwrap();
    let (output, transcript) = attach_from(&hub, &space);
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    fs::remove_file(laptop.root.path().join("zmx-attach-ends-session")).unwrap();
    fs::write(&sessions, &listed).unwrap();
    let (output, transcript) = attach_from(&hub, "-");
    assert!(
        !output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    assert!(transcript.contains("no previous space"), "{transcript}");
    let (output, transcript) = attach_from(&hub, &space);
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    let calls = || fs::read_to_string(laptop.root.path().join("zmx-calls")).unwrap();
    let before = calls().matches(r#"["attach", "persist"]"#).count();
    let (output, transcript) = attach_from(&hub, "-");
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    assert_eq!(
        calls().matches(r#"["attach", "persist"]"#).count(),
        before + 1
    );
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn a_signal_ends_an_attach_to_another_machine_leaving_the_terminal_as_it_was() {
    let hub = machine(true, "app");
    let (laptop, space, mut agent) = laptop_agent(&hub);
    let RemoteClient {
        mut viewer,
        mut master,
        slave,
        initial,
    } = remote_client(&hub, &laptop, &space, "dumb", "exec sleep 600");
    assert!(!initial.contains("\x1b[=0u"), "{initial:?}");
    rustix::process::kill_process(Pid::from_child(&viewer), Signal::TERM).unwrap();
    let status = wait_for("the attach to end", || viewer.try_wait().unwrap());
    assert!(!status.success(), "{status}");
    let mut shown = Vec::new();
    let _ = master.read_to_end(&mut shown);
    let shown = String::from_utf8_lossy(&shown);
    assert!(shown.contains("\x1b[?1000l"), "{shown:?}");
    let settings = rustix::termios::tcgetattr(&slave).unwrap();
    assert!(
        (settings.local_modes).contains(rustix::termios::LocalModes::ICANON),
        "the terminal stayed raw"
    );
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn an_attach_during_a_launch_shows_the_agent_s_session_not_the_place_opened_for_it() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let root = laptop.root.path();
    let bin = root.join("bin");
    install_test_script(bin.join("zmx-passthrough"), PASSTHROUGH_ZMX);
    // The agent's wrapper finds its place, and so registers, once the hold
    // is gone.
    install_test_script(
        bin.join("zmx"),
        "#!/bin/sh\nif [ \"$1\" = list ] && [ \"$ZMX_SESSION\" = persist ]; then\n\
         while [ -e \"${ZMX_TEST_ROOT:-$HOME}/zmx-hold\" ]; do sleep 0.1; done\nfi\n\
         exec \"$(dirname \"$0\")/zmx-passthrough\" \"$@\"\n",
    );
    install_test_script(
        bin.join("claude"),
        "#!/bin/sh\ntrap 'exit 0' TERM\nwhile kill -0 \"$PPID\" 2>/dev/null; do sleep 1; done\n",
    );
    crate::support::zmx::prepare_ownership_lock(root);
    let space = workspace(&laptop, "attached");
    listed(&hub, &space, &laptop_id);
    fs::write(
        root.join("zmx-sessions"),
        "  name=opened\tpid=1\tclients=0\n  name=persist\tpid=2\tclients=0\n",
    )
    .unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let opened = Origin::created(HostName::Zmx, "opened".into());
    runtime
        .block_on(record_owned_place(
            &app(&laptop),
            &space.as_str().into(),
            opened,
        ))
        .unwrap();
    let hold = root.join("zmx-hold");
    fs::write(&hold, "").unwrap();
    let mut agent = laptop
        .command()
        .env("ZMX_SESSION", "persist")
        .args([
            "start", "--in", &space, "--here", "--now", "--agent", "claude",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for("the launch starting", || {
        let queue = queued_entries(laptop.ok(&["queue"]));
        (queue.as_array().unwrap().iter())
            .any(|entry| entry["space_id"] == space.as_str() && entry["state"] == "starting")
            .then_some(())
    });
    let chosen = runtime.block_on(async {
        let (mut frames, _keys) = attach(
            &app(&hub),
            SpaceSelector::id(&space.as_str().into()),
            viewer(),
        )
        .await
        .unwrap();
        let mut screen = Vec::new();
        loop {
            match frames.next().await.unwrap() {
                Some(FromSession::Session(chosen)) => return (chosen.name, screen),
                Some(FromSession::Screen(bytes)) => {
                    screen.extend(bytes);
                    // The attach waits for the launch, which the hold keeps
                    // from registering its agent.
                    if String::from_utf8_lossy(&screen).contains("Starting") {
                        let _ = fs::remove_file(&hold);
                    }
                }
                Some(other) => panic!("{other:?} before a session was chosen"),
                None => panic!("the attach ended before choosing a session"),
            }
        }
    });
    let _ = fs::remove_file(&hold);
    agent.kill().unwrap();
    agent.wait().unwrap();
    let (session, screen) = chosen;
    assert_eq!(session, "persist", "{}", String::from_utf8_lossy(&screen));
}

#[test]
fn a_space_s_process_is_refused_an_attach_on_another_machine() {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, &hub, "laptop");
    let space = workspace(&laptop, "attached");
    listed(&hub, &space, &laptop_id);
    let own = workspace(&hub, "own");
    let issued = hub.request(serde_json::json!({"issue_scope": {"space": own}}));
    let token = issued["data"].as_str().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let daemon = app(&hub).scope(token.into());
    let refused = runtime.block_on(attach(
        &daemon,
        SpaceSelector::id(&space.as_str().into()),
        viewer(),
    ));
    let error = format!("{:#}", refused.err().expect("a refusal"));
    assert!(error.contains("outside scoped executions"), "{error}");
}

#[test]
fn remote_attach_resets_keyboard_modes_before_forwarding_ctrl_x() {
    let hub = machine(true, "app");
    let (laptop, space, mut agent) = laptop_agent(&hub);
    let mut client = remote_client(
        &hub,
        &laptop,
        &space,
        "xterm-256color",
        "dd bs=1 count=2 2>/dev/null",
    );
    let initial = &client.initial;
    let before = initial.split_once("ready for keys").unwrap().0;
    let (_, primary) = before
        .split_once("\x1b[?47h\x1b[=0u\x1b[?47l")
        .unwrap_or_else(|| panic!("{initial:?}"));
    assert!(primary.contains("\x1b[=0u"), "{initial:?}");
    assert!(primary.contains("\x1b[>4;0m"), "{initial:?}");
    client.master.write_all(b"\x18!").unwrap();
    let shown = client.finish();
    assert!(shown.contains("\x18!"), "{shown:?}");
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn remote_attach_relays_each_mouse_report_and_each_copy_on_release_once() {
    let hub = machine(true, "app");
    let (laptop, space, mut agent) = laptop_agent(&hub);
    let mut client = remote_client(
        &hub,
        &laptop,
        &space,
        "xterm-256color",
        r#"python3 -c '
import os
os.write(1, b"\033[?1004h")
while True:
    byte = os.read(0, 1)
    if byte in (b"", b"!"):
        break
    os.write(1, byte)
    if byte in (b"m", b"O"):
        os.write(1, b"\033]52;c;YWJj\007")
'"#,
    );
    let drag = "\x1b[<0;1;2M\x1b[<32;2;2M\x1b[<32;3;2M";
    let release = "\x1b[<0;3;2m";
    let hover = "\x1b[<35;4;2M";
    let copy = "\x1b]52;c;YWJj\x07";
    let foreground = format!("{drag}{release}{copy}{hover}");
    write!(client.master, "{drag}{release}{hover}").unwrap();
    let shown = client.read_through(hover);
    assert!(shown.ends_with(&foreground), "{shown:?}");

    client.master.write_all(b"\x1b[O.").unwrap();
    let background = client.read_through(".");
    assert_eq!(background, "\x1b[O.");

    write!(client.master, "\x1b[I{drag}{release}{hover}").unwrap();
    client.master.write_all(b"!").unwrap();
    let shown = client.finish();
    assert!(
        shown.starts_with(&format!("\x1b[I{foreground}")),
        "{shown:?}"
    );
    assert_eq!(shown.matches(copy).count(), 1, "{shown:?}");
    agent.kill().unwrap();
    agent.wait().unwrap();
}

struct RemoteClient {
    viewer: std::process::Child,
    master: fs::File,
    slave: fs::File,
    initial: String,
}

impl RemoteClient {
    fn read_through(&mut self, marker: &str) -> String {
        let mut transcript = Vec::new();
        wait_for("the viewer to show the remote response", || {
            let _ = self.master.read_to_end(&mut transcript);
            transcript.ends_with(marker.as_bytes()).then_some(())
        });
        String::from_utf8(transcript).unwrap()
    }

    fn finish(mut self) -> String {
        let status = wait_for("the remote client to exit", || {
            self.viewer.try_wait().unwrap()
        });
        let mut transcript = Vec::new();
        let _ = self.master.read_to_end(&mut transcript);
        let shown = String::from_utf8(transcript).unwrap();
        assert!(status.success(), "{status} {shown:?}");
        shown
    }
}

fn remote_client(hub: &Base, laptop: &Base, space: &str, term: &str, script: &str) -> RemoteClient {
    let bin = laptop.root.path().join("bin");
    fs::rename(bin.join("zmx"), bin.join("zmx-passthrough")).unwrap();
    install_test_script(
        bin.join("zmx"),
        format!(
            r#"#!/bin/sh
if [ "$1" = attach ]; then
    stty raw -echo || exit 1
    printf 'ready for keys'
    {script}
    exit
fi
exec "$(dirname "$0")/zmx-passthrough" "$@"
"#
        ),
    );
    let (mut master, slave) = pty::open();
    let viewer = hub
        .command()
        .env("TERM", term)
        .args(["attach", space])
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave.try_clone().unwrap())
        .spawn()
        .unwrap();
    let mut transcript = Vec::new();
    wait_for("the remote client to enter raw mode", || {
        let _ = master.read_to_end(&mut transcript);
        String::from_utf8_lossy(&transcript)
            .contains("ready for keys")
            .then_some(())
    });
    RemoteClient {
        viewer,
        master,
        slave,
        initial: String::from_utf8_lossy(&transcript).into_owned(),
    }
}
