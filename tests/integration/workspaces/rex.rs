//! Test commands never inherit the runner's Rex variables, and every Rex
//! call names the isolated server, so nothing reaches the user's server.
use super::*;

const APP_BIN_DIR: &str = "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS";

fn installed_rex() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::env::var_os("REX_BIN_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(std::env::split_paths(&path))
        .chain([PathBuf::from(APP_BIN_DIR)]);
    dirs.map(|dir| dir.join("rex")).find(|rex| rex.is_file())
}

struct RexServer {
    child: Child,
    program: PathBuf,
    socket: PathBuf,
    root: PathBuf,
}

impl RexServer {
    fn start(fixture: &Fixture) -> Option<Self> {
        let Some(program) = installed_rex() else {
            eprintln!("skipped: Rex is not installed");
            return None;
        };
        let root = fixture.root.path().to_owned();
        let socket = root.join("rex.sock");
        fs::write(root.join("rex-init.lua"), "").unwrap();
        let child = support::isolated(&root, &program)
            .args(["server", "run", "--listen"])
            .arg(&socket)
            .arg("--state-dir")
            .arg(root.join("rex-state"))
            .arg("--config")
            .arg(root.join("rex-init.lua"))
            .arg("--exit-empty")
            // Blocks inherit it, so Shoal in them reaches this server.
            .env("REX_SERVER", &socket)
            .env("PATH", fixture.interactive_path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let server = Self {
            child,
            program,
            socket,
            root,
        };
        wait_until("the Rex server to start", || {
            server.rex(&["ls", "--json"]).status.success()
        });
        Some(server)
    }

    #[track_caller]
    fn rex(&self, args: &[&str]) -> Output {
        support::run::output(
            support::isolated(&self.root, &self.program)
                .arg("--server")
                .arg(&self.socket)
                .arg("--autostart=false")
                .args(args),
        )
    }

    #[track_caller]
    fn json(&self, args: &[&str]) -> Value {
        match self.answer(args) {
            Ok(value) => value,
            Err(failure) => panic!("rex {args:?}: {failure}"),
        }
    }

    #[track_caller]
    fn answer(&self, args: &[&str]) -> Result<Value, String> {
        let output = self.rex(args);
        serde_json::from_slice(&output.stdout)
            .ok()
            .filter(|_| output.status.success())
            .ok_or_else(|| printed(&output).to_string())
    }

    #[track_caller]
    fn session(&self, label: &str, cwd: &Path) -> (String, String) {
        let created = self.json(&["new", label, "-c", cwd.to_str().unwrap(), "--json"]);
        (
            created["session_id"].as_str().unwrap().to_owned(),
            created["initial_windows"][0]["block_ids"][0]
                .as_str()
                .unwrap()
                .to_owned(),
        )
    }

    fn inside<'a>(&self, command: &'a mut Command, block: &str) -> &'a mut Command {
        command
            .env("REX_BLOCK", block)
            .env("REX_SERVER", &self.socket)
            .env("REX_BIN_DIR", self.program.parent().unwrap())
    }

    #[track_caller]
    fn windows(&self, session: &str) -> Vec<String> {
        self.json(&["window", "ls", "-s", session, "--json"])["windows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|window| window["label"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    #[track_caller]
    fn blocks(&self, session: &str) -> Vec<String> {
        match self.listed_blocks(session, "label") {
            Ok(labels) => labels,
            Err(failure) => panic!("listing {session}'s blocks: {failure}"),
        }
    }

    #[track_caller]
    fn listed_blocks(&self, session: &str, field: &str) -> Result<Vec<String>, String> {
        let input = serde_json::json!({"session_id": session}).to_string();
        let listed = self.answer(&["api", "call", "session.list_blocks", &input])?;
        Ok(listed["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|block| block[field].as_str().unwrap_or_default().to_owned())
            .collect())
    }

    #[track_caller]
    fn block_in(&self, session: &str, label: &str) -> String {
        let windows = self.json(&["window", "ls", "-s", session, "--json"]);
        let window = windows["windows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|window| window["label"] == label)
            .unwrap();
        window["layers"][0]["blocks"][0]["block_id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[track_caller]
    fn screen(&self, block: &str) -> String {
        String::from_utf8_lossy(&self.rex(&["capture", "-b", block]).stdout).into_owned()
    }

    #[track_caller]
    fn wait_until(&self, what: &str, mut done: impl FnMut() -> bool) {
        if try_wait_for(|| done().then_some(())).is_none() {
            panic!("timed out waiting for {what}\n{}", self.report());
        }
    }

    fn report(&self) -> String {
        let version = self.rex(&["version", "--json"]);
        let sessions = match self.answer(&["ls", "--json"]) {
            Ok(listed) => listed["sessions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|session| self.session_report(session))
                .collect(),
            Err(failure) => format!("\nrex ls: {failure}"),
        };
        format!("rex version: {}{sessions}", printed(&version))
    }

    fn session_report(&self, session: &Value) -> String {
        let id = session["session_id"].as_str().unwrap_or_default();
        let label = &session["label"];
        match self.listed_blocks(id, "block_id") {
            Ok(blocks) => blocks
                .iter()
                .map(|block| format!("\n--- {block} in {label} shows:\n{}", self.screen(block)))
                .collect(),
            Err(failure) => format!("\n--- the blocks of {label}: {failure}"),
        }
    }

    #[track_caller]
    fn block_open(&self, block: &str) -> bool {
        self.rex(&["block", "inspect", block, "--json"])
            .status
            .success()
    }

    #[track_caller]
    fn type_shoal(&self, fixture: &Fixture, block: &str, args: &str) {
        let line = format!(
            " '{}' --state-dir '{}' {args}\r",
            support::shoal_binary(),
            fixture.root.path().join("state").display()
        );
        let output = self.rex(&["send", "-b", block, &line]);
        assert!(output.status.success(), "{}", printed(&output));
    }
}

impl Drop for RexServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn additions_open_owned_windows_that_removal_closes_leaving_the_users_blocks() {
    let fixture = Fixture::with_config(Some(&format!(
        "machine.max_heavy_agents = 1000\n{SLEEPING_AGENT}"
    )));
    let Some(rex) = RexServer::start(&fixture) else {
        return;
    };
    let (session, users) = rex.session("caller", &fixture.repo);
    let repo = fixture.repo.to_str().unwrap();
    let (output, transcript) = fixture.interactive_command(
        rex.inside(
            fixture.command().current_dir(&fixture.repo).args([
                "start", "--wait", repo, "--branch", "placed", "--agent", "pi",
            ]),
            &users,
        ),
        "",
    );
    assert!(output.status.success(), "{} {transcript}", printed(&output));
    // The wrapper records its place once its execution registers, so wait
    // for the session itself.
    rex.wait_until("the agent to run in its window", || {
        fixture
            .ok(&["list"])
            .as_array()
            .unwrap()
            .iter()
            .any(|workspace| workspace["name"] == "placed")
    });
    let windows = rex.windows(&session);
    assert!(windows.contains(&"placed".to_owned()), "{windows:?}");
    rex.wait_until(AGENT_RUNNING, || agent_running(&fixture, "placed"));
    // The place the agent's start opened records itself once its worker
    // runs there, which can follow the agent's registration.
    rex.wait_until("the place to record itself", || {
        sessions(&fixture, "placed") == ["placed"]
    });
    let placed = rex.block_in(&session, "placed");
    rex.wait_until("the agent's output to show", || {
        rex.screen(&placed).contains("agent ran")
    });
    let screen = rex.screen(&placed);
    assert!(!screen.contains("internal"), "{screen}");

    rex.type_shoal(
        &fixture,
        &users,
        &format!("run --workspace {} -- sleep 600", fixture.id("placed")),
    );
    rex.wait_until("the user's command to run", || {
        executions(&fixture, "placed") == 2
    });
    fixture.ok(&["rm", "--wait", &fixture.id("placed"), "--yes"]);
    rex.wait_until("the window Shoal opened to close", || {
        !rex.windows(&session).contains(&"placed".to_owned())
    });
    assert!(rex.block_open(&users));
}

#[test]
fn split_placement_opens_additions_and_chats_beside_the_callers_block() {
    let fixture = Fixture::with_config(Some(&format!(
        "machine.max_heavy_agents = 1000\n[terminal.rex]\nplacement = 'split'\n{SLEEPING_AGENT}"
    )));
    let Some(rex) = RexServer::start(&fixture) else {
        return;
    };
    let (session, users) = rex.session("caller", &fixture.repo);
    let windows = rex.windows(&session);
    let repo = fixture.repo.to_str().unwrap();
    let launch = |args: &[&str]| {
        let (output, transcript) = fixture.interactive_command(
            rex.inside(
                fixture.command().current_dir(&fixture.repo).args(args),
                &users,
            ),
            "",
        );
        assert!(output.status.success(), "{} {transcript}", printed(&output));
    };
    launch(&[
        "start", "--wait", repo, "--branch", "placed", "--agent", "pi",
    ]);
    rex.wait_until(AGENT_RUNNING, || agent_running(&fixture, "placed"));
    // The queue's start records the place it opened once its worker runs
    // there.
    rex.wait_until("the split to record its place", || {
        sessions(&fixture, "placed") == ["placed"]
    });
    assert_eq!(rex.windows(&session), windows);
    launch(&[
        "start", "--mode", "chat", repo, "--name", "talk", "--agent", "pi",
    ]);
    rex.wait_until("the chat to open beside the caller", || {
        rex.blocks(&session).len() == 3
    });
    assert_eq!(rex.windows(&session), windows);

    fixture.ok(&["rm", "--wait", &fixture.id("placed"), "--yes"]);
    rex.wait_until("the split Shoal opened to close", || {
        !rex.blocks(&session).contains(&"placed".to_owned())
    });
    assert!(rex.block_open(&users));
    assert_eq!(rex.windows(&session), windows);
}

#[test]
fn chat_rename_relabels_a_block_that_still_shows_the_old_name() {
    let fixture = Fixture::new();
    let Some(rex) = RexServer::start(&fixture) else {
        return;
    };
    let repository = fixture.ok(&["repo", "ls"])[0].clone();
    let (session, block) = rex.session("caller", &fixture.repo);
    let window = rex.json(&["window", "ls", "-s", &session, "--json"])["windows"][0]["window_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let label = |label: &str| {
        let input = serde_json::json!({"session_id": session, "window_id": window, "label": label})
            .to_string();
        rex.json(&["api", "call", "session.set_window_label", &input]);
    };
    fixture.chat_at(
        &repository,
        "talk",
        serde_json::json!({
            "host": "rex", "group": session, "place": block, "owned": true,
            "data": {"server": rex.socket, "bin_dir": rex.program.parent().unwrap()}
        }),
    );

    label("talk");
    fixture.ok(&["set", &fixture.id("talk"), "--name", "topic"]);
    assert_eq!(rex.windows(&session), ["topic"]);
    label("notes");
    fixture.ok(&["set", &fixture.id("topic"), "--name", "other"]);
    assert_eq!(rex.windows(&session), ["notes"]);
}

#[test]
fn a_rename_relabels_a_block_that_still_shows_its_label() {
    let fixture = Fixture::new();
    let Some(rex) = RexServer::start(&fixture) else {
        return;
    };
    let (session, block) = rex.session("caller", &fixture.repo);
    let window = rex.json(&["window", "ls", "-s", &session, "--json"])["windows"][0]["window_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let label = |label: &str| {
        let input = serde_json::json!({"session_id": session, "window_id": window, "label": label})
            .to_string();
        rex.json(&["api", "call", "session.set_window_label", &input]);
    };
    let titled = fixture.add("titled")["id"].as_str().unwrap().to_owned();
    let recorded = fixture.request(serde_json::json!({"record_owned_place": {
        "workspace": titled,
        "origin": {"host": "rex", "group": session, "place": block, "owned": true,
            "data": {"server": rex.socket, "bin_dir": rex.program.parent().unwrap()}},
    }}));
    assert!(recorded.get("error").is_none(), "{recorded}");

    label("titled");
    fixture.ok(&["set", &titled, "--name", "Login retries"]);
    assert_eq!(rex.windows(&session), ["Login retries"]);
    label("notes");
    fixture.ok(&["set", &titled, "--name", "Login backoff"]);
    assert_eq!(rex.windows(&session), ["notes"]);
}

#[test]
fn demos_fall_back_to_the_configured_session_and_take_input() {
    let fixture = Fixture::with_config(Some("[terminal.rex]\nsession_name = 'demos'\n"));
    let Some(rex) = RexServer::start(&fixture) else {
        return;
    };
    fixture.add("tried");
    let demo = |args: &[&str]| {
        let output = fixture.output(rex.inside(
            fixture.command().arg("--json").arg("demo").args(args),
            "block:gone",
        ));
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    demo(&[
        "start",
        "--workspace",
        &fixture.id("tried"),
        "--",
        "sh",
        "-c",
        "echo ready; read line; echo \"got $line\"; exec sleep 600",
    ]);
    let sessions = rex.json(&["ls", "--json"]);
    let session = sessions["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|session| session["label"] == "demos")
        .unwrap_or_else(|| panic!("{sessions}"))["session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let screen = || {
        demo(&["screen", "demo", "--workspace", &fixture.id("tried")])["screen"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    rex.wait_until("the demo to run", || screen().contains("ready"));
    send_until_shown(
        "the demo to read its input",
        || {
            demo(&[
                "send",
                "demo",
                "--workspace",
                &fixture.id("tried"),
                "hello\r",
            ]);
        },
        screen,
        "got hello",
    );
    demo(&["stop", "--workspace", &fixture.id("tried")]);
    rex.wait_until("the demo's window to close", || {
        !rex.windows(&session)
            .iter()
            .any(|window| window.contains("demo"))
    });
}

/// Send keys until `screen` shows `expected`, again after each few seconds
/// without it: nothing on a screen proves its program has the terminal and
/// is reading, so the first keys may be lost, while later ones are harmless.
/// Times out with the last screen.
fn send_until_shown(
    what: &str,
    mut send: impl FnMut(),
    mut screen: impl FnMut() -> String,
    expected: &str,
) {
    let mut shown = String::new();
    let mut sent: Option<Instant> = None;
    let found = try_wait_for(|| {
        shown = screen();
        if shown.contains(expected) {
            return Some(());
        }
        if sent.is_none_or(|sent| sent.elapsed() >= Duration::from_secs(5)) {
            send();
            sent = Some(Instant::now());
        }
        None
    });
    assert!(found.is_some(), "timed out waiting for {what}:\n{shown}");
}

#[test]
fn a_workspace_whose_block_is_gone_has_no_session_to_attach() {
    let fixture = Fixture::new();
    let Some(rex) = RexServer::start(&fixture) else {
        return;
    };
    fixture.add("gone");
    let (_, block) = rex.session("work", &fixture.repo);
    rex.type_shoal(
        &fixture,
        &block,
        &format!("run --workspace {} -- sleep 600", fixture.id("gone")),
    );
    rex.wait_until("the command's place to be recorded", || {
        sessions(&fixture, "gone").len() == 1
    });
    // Named, the session is attached as it is, and the space's stopped agent
    // stays as it is.
    let session = sessions(&fixture, "gone").remove(0);
    let attach = || {
        let args = ["attach", &fixture.id("gone"), "--session", &session];
        fixture.interactive_command(rex.inside(fixture.command().args(args), &block), "")
    };
    let (attached, transcript) = attach();
    assert!(
        attached.status.success(),
        "{} {transcript}",
        printed(&attached)
    );
    assert!(rex.block_open(&block));
    assert!(rex.rex(&["block", "close", &block]).status.success());
    let (refused, transcript) = attach();
    assert!(
        !refused.status.success(),
        "{} {transcript}",
        printed(&refused)
    );
}

#[test]
fn a_zmx_session_started_from_a_rex_block_with_rex_off_leaves_the_block_alone() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1000\n[terminal.rex]\nenabled = false\n[agents.profiles.pi]\ncommand = ['sh', '-c', 'exit 0']\n",
    ));
    let Some(rex) = RexServer::start(&fixture) else {
        return;
    };
    fixture.add("plain");
    fixture.add("owner");
    let (_, block) = rex.session("mine", &fixture.repo);
    let recorded = fixture.request(serde_json::json!({"record_owned_place": {
        "workspace": fixture.id("owner"),
        "origin": {"host": "rex", "place": block, "data": {
            "server": rex.socket.to_str().unwrap(),
            "bin_dir": rex.program.parent().unwrap().to_str().unwrap(),
        }},
    }}));
    assert!(recorded.get("error").is_none(), "{recorded}");
    let (output, transcript) = fixture.terminal_command(
        rex.inside(
            fixture.command().args([
                "start",
                "--in",
                &fixture.id("plain"),
                "--here",
                "--agent",
                "pi",
            ]),
            &block,
        ),
        "",
        true,
    );
    assert!(output.status.success(), "{} {transcript}", printed(&output));
    let zmx_calls = fs::read_to_string(fixture.root.path().join("zmx-calls")).unwrap_or_default();
    assert!(zmx_calls.contains("attach"), "{zmx_calls} {transcript}");
    fixture.ok(&["rm", "--wait", &fixture.id("plain"), "--yes"]);
    fixture.ok(&["cleanup"]);
    assert!(rex.block_open(&block));
}

#[test]
fn a_refused_rex_window_fails_the_launch_without_starting_in_zmx() {
    let fixture = Fixture::with_config(Some(SLEEPING_AGENT));
    let bin = fixture.root.path().join("rex-bin");
    install_test_script(
        bin.join("rex"),
        r#"#!/bin/sh
case "$*" in
    *version*) echo '{"rex_version":"1.0.1","api_revision":31}' ;;
    *"block inspect"*) echo '{"session_id":"session:1","block":{}}' ;;
    *session.new_window*) echo 'window limit reached' >&2; exit 1 ;;
    *) exit 9 ;;
esac
"#,
    );
    let output = fixture.output(
        fixture
            .command()
            .env("REX_BLOCK", "block:caller")
            .env("REX_BIN_DIR", bin)
            .env("REX_SERVER", fixture.root.path().join("rex.sock"))
            .args([
                "--json",
                "start",
                "--wait",
                fixture.repo.to_str().unwrap(),
                "--branch",
                "full",
                "--agent",
                "pi",
            ]),
    );
    assert!(output.status.success(), "{}", printed(&output));
    let id = fixture.id("full");
    let failed = try_wait_for(|| {
        let queue = support::queued_entries(fixture.ok(&["queue"]));
        queue
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["space_id"] == id && entry["state"] == "failed")
            .cloned()
    })
    .expect("the queue to report the failed Rex launch");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("window limit reached"),
        "{failed}"
    );
    assert_eq!(executions(&fixture, "full"), 0);
    let calls = fs::read_to_string(fixture.root.path().join("zmx-calls")).unwrap_or_default();
    assert!(!calls.contains("attach"), "{calls}");
}
