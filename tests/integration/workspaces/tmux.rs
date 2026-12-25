//! Test commands never inherit the runner's tmux variables, and
//! `TMUX_TMPDIR` puts the default server's socket in the fixture, so nothing
//! reaches the user's server.
use super::*;

struct TmuxServer {
    root: PathBuf,
    socket: String,
    tmux_var: String,
    session: String,
    users: String,
}

impl TmuxServer {
    fn start(fixture: &Fixture) -> Option<Self> {
        Self::start_on(fixture, "default")
    }

    fn start_on(fixture: &Fixture, name: &str) -> Option<Self> {
        if !Command::new("tmux")
            .arg("-V")
            .output()
            .is_ok_and(|output| output.status.success())
        {
            eprintln!("skipped: tmux is not installed");
            return None;
        }
        let root = fixture.root.path().to_owned();
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        if !bin.join("tmux").exists() {
            link_runner_program(&bin, "tmux");
        }
        // tmux makes its socket directory below `TMUX_TMPDIR`, not that.
        fs::create_dir_all(root.join("t")).unwrap();
        let output = support::isolated(&root, "tmux")
            .env("PATH", fixture.interactive_path())
            .env("SHELL", "/bin/sh")
            .current_dir(&fixture.repo)
            .args([
                "-L",
                name,
                "new-session",
                "-d",
                "-s",
                "caller",
                "-n",
                "mine",
                "-P",
                "-F",
                "#{pane_id} #{session_id} #{pid} #{socket_path}",
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        let started = String::from_utf8(output.stdout).unwrap();
        let fields: Vec<&str> = started.trim_end().splitn(4, ' ').collect();
        let [users, session, pid, socket] = fields[..] else {
            panic!("unexpected tmux output {started}");
        };
        Some(Self {
            tmux_var: format!("{socket},{pid},{}", session.trim_start_matches('$')),
            root,
            socket: socket.to_owned(),
            session: session.to_owned(),
            users: users.to_owned(),
        })
    }

    fn tmux(&self, args: &[&str]) -> Output {
        support::isolated(&self.root, "tmux")
            .arg("-S")
            .arg(&self.socket)
            .args(args)
            .output()
            .unwrap()
    }

    fn lines(&self, args: &[&str]) -> Vec<String> {
        let output = self.tmux(args);
        assert!(
            output.status.success(),
            "tmux {args:?}: {}",
            printed(&output)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn inside<'a>(&self, command: &'a mut Command) -> &'a mut Command {
        command
            .env("TMUX", &self.tmux_var)
            .env("TMUX_PANE", &self.users)
    }

    fn windows(&self) -> Vec<String> {
        self.lines(&["list-windows", "-t", &self.session, "-F", "#{window_name}"])
    }

    fn panes(&self) -> Vec<String> {
        self.lines(&["list-panes", "-a", "-F", "#{pane_id}"])
    }

    fn pane_open(&self, pane: &str) -> bool {
        self.panes().iter().any(|open| open == pane)
    }

    fn instance(&self) -> String {
        self.lines(&["display", "-p", "-t", &self.users, "#{pid}:#{start_time}"])[0].clone()
    }

    fn type_shoal(&self, fixture: &Fixture, pane: &str, args: &str) {
        let line = format!(
            " '{}' --state-dir '{}' {args}",
            support::shoal_binary(),
            fixture.root.path().join("state").display()
        );
        let output = self.tmux(&["send-keys", "-t", pane, "-l", "--", &line]);
        assert!(output.status.success(), "{}", printed(&output));
        let output = self.tmux(&["send-keys", "-t", pane, "Enter"]);
        assert!(output.status.success(), "{}", printed(&output));
    }
}

impl Drop for TmuxServer {
    fn drop(&mut self) {
        let _ = self.tmux(&["kill-server"]);
    }
}

#[test]
fn additions_open_owned_windows_that_removal_closes_leaving_the_users_panes() {
    let fixture = Fixture::with_config(Some(&format!(
        "machine.max_heavy_agents = 1000\n[terminal.tmux]\nenabled = true\n{SLEEPING_AGENT}"
    )));
    let Some(tmux) = TmuxServer::start(&fixture) else {
        return;
    };
    let repo = fixture.repo.to_str().unwrap();
    let (output, transcript) = fixture.interactive_command(
        tmux.inside(fixture.command().current_dir(&fixture.repo).args([
            "start", "--wait", repo, "--branch", "placed", "--agent", "pi",
        ])),
        "",
    );
    assert!(output.status.success(), "{} {transcript}", printed(&output));
    wait_for_agent(&fixture, "placed");
    let windows = tmux.windows();
    assert!(windows.contains(&"placed".to_owned()), "{windows:?}");
    // The place the agent's start opened records itself once its worker
    // runs there, which can follow the agent's registration.
    wait_until("the place to record itself", || {
        sessions(&fixture, "placed") == ["placed"]
    });

    tmux.type_shoal(
        &fixture,
        &tmux.users,
        &format!("run --workspace {} -- sleep 600", fixture.id("placed")),
    );
    wait_until("the user's command to run", || {
        executions(&fixture, "placed") == 2
    });
    fixture.ok(&["rm", "--wait", &fixture.id("placed"), "--yes"]);
    wait_until("the window Shoal opened to close", || {
        !tmux.windows().contains(&"placed".to_owned())
    });
    assert!(tmux.pane_open(&tmux.users));
}

#[test]
fn split_placement_opens_additions_beside_the_callers_pane() {
    let fixture = Fixture::with_config(Some(&format!(
        "machine.max_heavy_agents = 1000\n[terminal.tmux]\nenabled = true\nplacement = 'split'\n{SLEEPING_AGENT}"
    )));
    let Some(tmux) = TmuxServer::start(&fixture) else {
        return;
    };
    let windows = tmux.windows();
    let repo = fixture.repo.to_str().unwrap();
    let (output, transcript) = fixture.interactive_command(
        tmux.inside(fixture.command().current_dir(&fixture.repo).args([
            "start", "--wait", repo, "--branch", "placed", "--agent", "pi",
        ])),
        "",
    );
    assert!(output.status.success(), "{} {transcript}", printed(&output));
    wait_for_agent(&fixture, "placed");
    assert_eq!(tmux.windows(), windows);
    assert_eq!(tmux.panes().len(), 2);

    fixture.ok(&["rm", "--wait", &fixture.id("placed"), "--yes"]);
    wait_until("the split Shoal opened to close", || {
        tmux.panes().len() == 1
    });
    assert!(tmux.pane_open(&tmux.users));
    assert_eq!(tmux.windows(), windows);
}

#[test]
fn tmux_off_leaves_launches_from_its_panes_to_zmx() {
    let fixture = Fixture::with_config(Some(
        "machine.max_heavy_agents = 1000\n[agents.profiles.pi]\ncommand = ['sh', '-c', 'exit 0']\n",
    ));
    let Some(tmux) = TmuxServer::start(&fixture) else {
        return;
    };
    fixture.add("plain");
    let (output, transcript) = fixture.terminal_command(
        tmux.inside(fixture.command().args([
            "start",
            "--in",
            &fixture.id("plain"),
            "--here",
            "--agent",
            "pi",
        ])),
        "",
        true,
    );
    assert!(output.status.success(), "{} {transcript}", printed(&output));
    let zmx_calls = fs::read_to_string(fixture.root.path().join("zmx-calls")).unwrap_or_default();
    assert!(zmx_calls.contains("attach"), "{zmx_calls} {transcript}");
    assert_eq!(tmux.panes(), std::slice::from_ref(&tmux.users));
}

#[test]
fn removal_closes_a_recorded_pane_only_on_the_server_that_created_it() {
    let fixture = Fixture::new();
    let Some(tmux) = TmuxServer::start(&fixture) else {
        return;
    };
    let record = |workspace: &str, pane: &str, instance: &str| {
        fixture.add(workspace);
        let recorded = fixture.request(serde_json::json!({"record_owned_place": {
            "workspace": fixture.id(workspace),
            "origin": {"host": "tmux", "place": pane, "owned": true,
                "data": {"socket": tmux.socket}, "instance": instance},
        }}));
        assert!(recorded.get("error").is_none(), "{recorded}");
    };
    let users = tmux.users.clone();
    let instance = tmux.instance();
    // A record from before the server restarted names another pane now
    // under the same ID.
    record("earlier", &users, "1:1");
    fixture.ok(&["rm", "--wait", &fixture.id("earlier"), "--yes"]);
    fixture.ok(&["cleanup"]);
    assert!(tmux.pane_open(&users));

    let opened = tmux.lines(&["split-window", "-d", "-P", "-F", "#{pane_id}"])[0].clone();
    record("current", &opened, &instance);
    fixture.ok(&["rm", "--wait", &fixture.id("current"), "--yes"]);
    wait_until("the recorded pane to close", || !tmux.pane_open(&opened));
    assert!(tmux.pane_open(&users));
}

impl TmuxServer {
    fn new_window(&self, name: &str) -> String {
        self.lines(&["new-window", "-d", "-n", name, "-P", "-F", "#{pane_id}"])[0].clone()
    }

    fn origin(&self, pane: &str) -> Value {
        serde_json::json!({"host": "tmux", "place": pane, "owned": true,
            "data": {"socket": self.socket}, "instance": self.instance()})
    }
}

#[test]
fn a_workspace_title_from_outside_tmux_relabels_the_window_on_its_recorded_server() {
    let fixture = Fixture::with_config(Some("[terminal.tmux]\nenabled = true\n"));
    // Only the record reaches this server: commands outside tmux reach the
    // default one.
    let Some(tmux) = TmuxServer::start_on(&fixture, "elsewhere") else {
        return;
    };
    fixture.add("titled");
    let opened = tmux.new_window("titled");
    for pane in [&opened, &tmux.users] {
        let recorded = fixture.request(serde_json::json!({"record_owned_place": {
            "workspace": fixture.id("titled"), "origin": tmux.origin(pane),
        }}));
        assert!(recorded.get("error").is_none(), "{recorded}");
    }

    fixture.ok(&["set", &fixture.id("titled"), "--name", "Login retries"]);
    assert_eq!(tmux.windows(), ["mine", "Login retries"]);
}

/// Rename the space `id` as a client of `shoal rpc` does, which cancels the
/// calls that wait when its input ends.
fn rename_over_rpc(fixture: &Fixture, id: &str, name: &str) {
    let schema = fixture.ok(&["rpc", "--schema"]);
    let protocol = &schema["info"]["version"];
    let messages = [
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "shoal/initialize",
            "params": {"protocol": protocol, "client": "tests"}}),
        serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "shoal/spaces/set",
            "params": {"space": id, "name": name}}),
    ];
    let frames: String = (messages.iter().map(Value::to_string))
        .map(|body| format!("Content-Length: {}\r\n\r\n{body}", body.len()))
        .collect();
    let answers = fixture.root.path().join("rpc-answers");
    let mut rpc = (fixture.command().arg("rpc"))
        .stdin(Stdio::piped())
        .stdout(fs::File::create(&answers).unwrap())
        .spawn()
        .unwrap();
    let mut input = rpc.stdin.take().unwrap();
    input.write_all(frames.as_bytes()).unwrap();
    let answers = || fs::read_to_string(&answers).unwrap();
    wait_until("the rename to be answered", || {
        answers().contains("\"id\":2")
    });
    drop(input);
    assert!(rpc.wait().unwrap().success());
    let renamed = format!("\"name\":\"{name}\"");
    assert!(answers().contains(&renamed), "{}", answers());
}

#[test]
fn a_rename_through_the_public_api_relabels_the_window() {
    let fixture = Fixture::with_config(Some(
        "[terminal.tmux]\nenabled = true\nwindow_name = '{branch}: {name}'\n",
    ));
    let Some(tmux) = TmuxServer::start(&fixture) else {
        return;
    };
    fixture.add("titled");
    let id = fixture.id("titled");
    let window = tmux.new_window("titled: titled");
    let recorded = fixture.request(serde_json::json!({"record_owned_place": {
        "workspace": id, "origin": tmux.origin(&window),
    }}));
    assert!(recorded.get("error").is_none(), "{recorded}");

    rename_over_rpc(&fixture, &id, "Login retries");
    assert_eq!(tmux.windows(), ["mine", "titled: Login retries"]);
    let output = tmux.tmux(&["rename-window", "-t", &window, "notes"]);
    assert!(output.status.success(), "{}", printed(&output));
    rename_over_rpc(&fixture, &id, "Login backoff");
    assert_eq!(tmux.windows(), ["mine", "notes"]);
}

#[test]
fn chat_rename_relabels_a_tmux_window_that_still_shows_the_old_name() {
    let fixture = Fixture::with_config(Some("[terminal.tmux]\nenabled = true\n"));
    let Some(tmux) = TmuxServer::start(&fixture) else {
        return;
    };
    let repository = fixture.ok(&["repo", "ls"])[0].clone();
    let start = |name: &str, pane: &str| {
        fixture.chat_at(&repository, name, serde_json::json!(tmux.origin(pane)));
    };
    start("talk", &tmux.new_window("talk"));
    start("notes", &tmux.users);

    fixture.ok(&["set", &fixture.id("talk"), "--name", "topic"]);
    fixture.ok(&["set", &fixture.id("notes"), "--name", "other"]);
    assert_eq!(tmux.windows(), ["mine", "topic"]);
}

#[test]
fn demos_open_in_the_configured_session_outside_tmux_and_take_input() {
    let fixture = Fixture::with_config(Some(
        "[terminal]\ndefault_host = 'tmux'\n[terminal.tmux]\nsession_name = 'demos'\n",
    ));
    let Some(tmux) = TmuxServer::start(&fixture) else {
        return;
    };
    fixture.add("tried");
    let demo = |args: &[&str]| {
        let output = fixture
            .command()
            .arg("--json")
            .arg("demo")
            .args(args)
            .output()
            .unwrap();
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
    let sessions = tmux.lines(&["list-sessions", "-F", "#{session_name}"]);
    assert!(sessions.contains(&"demos".to_owned()), "{sessions:?}");
    let screen = || {
        demo(&["screen", "demo", "--workspace", &fixture.id("tried")])["screen"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    wait_until("the demo to run", || screen().contains("ready"));
    let panes = tmux.lines(&["list-panes", "-a", "-F", "#{pane_id} #{window_name}"]);
    let (pane, _) = panes
        .iter()
        .filter_map(|line| line.split_once(' '))
        .find(|(_, window)| window.contains("demo"))
        .unwrap_or_else(|| panic!("{panes:?}"));
    let output = tmux.tmux(&["copy-mode", "-t", pane]);
    assert!(output.status.success(), "{}", printed(&output));
    demo(&[
        "send",
        "demo",
        "--workspace",
        &fixture.id("tried"),
        "hello;\r",
    ]);
    wait_until("the demo to read its input", || {
        screen().contains("got hello;")
    });
    demo(&["stop", "--workspace", &fixture.id("tried")]);
    wait_until("the demo's window to close", || {
        !tmux
            .lines(&["list-windows", "-t", "demos", "-F", "#{window_name}"])
            .iter()
            .any(|window| window.contains("demo"))
    });
}
