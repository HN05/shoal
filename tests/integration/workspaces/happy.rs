use super::chats::{CHAT_NAME, after_temp_dirs};
use super::forge::github_issue;
use super::start::{GUIDANCE_START, after_guidance, strip_shoal_arguments};
use super::*;

fn install_fake_happy(fixture: &Fixture) -> PathBuf {
    let bin = fixture.root.path().join("bin");
    let script = bin.join("happy");
    install_test_script_with_mode(&script, include_str!("../../fixtures/happy.py"), 0o700);
    // Happy starts these itself; launches need them on PATH.
    for agent in ["claude", "codex"] {
        let path = bin.join(agent);
        if !path.exists() {
            install_test_script_with_mode(&path, "#!/bin/sh\n", 0o700);
        }
    }
    fixture.root.path().join("happy-record")
}

fn process_alive(pid: u32) -> bool {
    rustix::process::test_kill_process(support::pid(pid)).is_ok()
}

const HAPPY_ENABLED: &str = "[agents.profiles.happy]\nenabled = true\n";

const NO_HOST: &str = "[terminal]\ndefault_host = 'herdr'\n[terminal.herdr]\nenabled = false\n";

#[test]
fn happy_agents_are_refused_until_enabled() {
    let fixture = Fixture::new();
    let record = install_fake_happy(&fixture);
    let output = fixture
        .command()
        .args([
            "start",
            "--wait",
            fixture.repo.to_str().unwrap(),
            "--branch",
            "happy-off",
            "--here",
            "--agent",
            "happy-claude",
        ])
        .env("HAPPY_RECORD", &record)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(fixture.ok(&["list"]), serde_json::json!([]));
}

#[test]
fn happy_sessions_launch_detached_tracked_and_stop_with_the_workspace() {
    let fixture = Fixture::with_config(Some(HAPPY_ENABLED));
    let record = install_fake_happy(&fixture);
    let server = FakeHappyServer::start(&fixture);
    log_in_to_happy(&fixture, &server);
    let state_file = fixture.root.path().join(".happy/daemon.state.json");
    for (operation, agent) in [("stop", "codex"), ("rm", "claude")] {
        let name = format!("happy-{agent}");
        let launch = if agent == "codex" {
            let output = fixture
                .command()
                .args([
                    "--json",
                    "start",
                    "--wait",
                    fixture.repo.to_str().unwrap(),
                    "--branch",
                    &name,
                    "--here",
                    "--agent",
                    "happy-codex",
                    "--",
                    "--yolo",
                ])
                .env("HAPPY_RECORD", &record)
                .output()
                .unwrap();
            assert!(output.status.success(), "{}", printed(&output));
            let mut lines = output
                .stdout
                .split(|b| *b == b'\n')
                .filter(|l| !l.is_empty());
            let workspace: Value = serde_json::from_slice(lines.next().unwrap()).unwrap();
            assert_eq!(workspace["name"], name);
            let launch: Value = serde_json::from_slice(lines.next().unwrap()).unwrap();
            assert!(lines.next().is_none());
            assert_eq!(launch["start"]["happy_daemon_recorded"], false);
            let session = launch["start"]["happy_session_id"].as_str().unwrap();
            assert!(server.first_message(session).starts_with(GUIDANCE_START));
            let config: toml::Value = toml::from_str(
                &fs::read_to_string(fixture.root.path().join(".codex/config.toml")).unwrap(),
            )
            .unwrap();
            let repository = fixture.ok(&["repo", "ls"])[0].clone();
            let directory = Path::new(repository["workspaces_dir"].as_str().unwrap());
            assert_eq!(
                config["projects"][directory.to_str().unwrap()]["trust_level"].as_str(),
                Some("trusted")
            );
            launch
        } else {
            let workspace = fixture.add(&name);
            fixture.ok(&[
                "acquire",
                "port",
                "web",
                "--space",
                &fixture.id(&name),
                "--reason",
                "server",
            ]);
            fs::create_dir_all(state_file.parent().unwrap()).unwrap();
            fs::write(&state_file, "{}").unwrap();
            let claude_config = fixture.root.path().join(".claude.json");
            fs::write(&claude_config, "{}").unwrap();
            let output = fixture
                .command()
                .args([
                    "--json",
                    "start",
                    "--in",
                    &fixture.id(&name),
                    "--here",
                    "--agent",
                    "happy-claude",
                    "--",
                    "--model",
                    "test",
                ])
                .env("HAPPY_RECORD", &record)
                .output()
                .unwrap();
            assert!(output.status.success(), "{}", printed(&output));
            assert_eq!(output.stderr, b"", "{}", printed(&output));
            let launch: Value = happy_launch(&output);
            assert_eq!(launch["space"]["id"], workspace["id"]);
            assert_eq!(launch["start"]["happy_daemon_recorded"], true);
            let config: Value =
                serde_json::from_str(&fs::read_to_string(&claude_config).unwrap()).unwrap();
            let repository = fixture.ok(&["repo", "ls"])[0].clone();
            let directory = Path::new(repository["workspaces_dir"].as_str().unwrap());
            assert_eq!(
                config["projects"][directory.to_str().unwrap()]["hasTrustDialogAccepted"],
                true
            );
            launch
        };
        let pid = launch["start"]["pid"].as_u64().unwrap() as u32;
        let execution_id = launch["start"]["execution_id"].as_str().unwrap();
        let log = PathBuf::from(launch["start"]["log"].as_str().unwrap());
        assert!(log.starts_with(fixture.root.path().join("state/workspaces")));
        let usage = fixture.section(&fixture.id(&name), "usage");
        let executions = usage["executions"].as_array().unwrap();
        assert_eq!(executions.len(), 1, "{usage}");
        assert_eq!(executions[0]["id"], execution_id);
        assert_eq!(executions[0]["group_id"], pid);
        assert_eq!(executions[0]["state"], "running");
        wait_until("fake happy record", || record.exists());
        let recorded = fs::read_to_string(&record).unwrap();
        let space = fixture.space(&fixture.id(&name));
        let path = fs::canonicalize(space["path"].as_str().unwrap()).unwrap();
        assert!(
            recorded.contains(&format!("cwd={}\n", path.display())),
            "{recorded}"
        );
        let expected_args = if agent == "codex" {
            "args=codex\0--happy-starting-mode\0remote\0--started-by\0daemon\0--yolo\0\n"
        } else {
            "args=claude\0--happy-starting-mode\0remote\0--started-by\0daemon\0--model\0test\0\n"
        };
        assert!(
            strip_shoal_arguments(&recorded, '\0').contains(expected_args),
            "{recorded}"
        );
        assert!(
            recorded.contains(&format!("execution={execution_id}\n")),
            "{recorded}"
        );
        assert!(
            recorded.contains(&format!("workspace={name}\n")),
            "{recorded}"
        );
        assert!(!recorded.contains("scope=\n"), "{recorded}");
        assert!(recorded.contains("stdin=eof\nstdout=notty\n"), "{recorded}");
        if agent == "claude" {
            let port = fixture.ok(&["leases", "port", "--space", &fixture.id(&name)])["reserved"]
                [0]["port"]
                .as_u64()
                .unwrap();
            assert!(recorded.contains(&format!("port={port}\n")), "{recorded}");
        }
        wait_until("happy output in the log", || {
            fs::read_to_string(&log).is_ok_and(|text| text.contains("hello from happy"))
        });
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.contains("happy stderr"), "{text}");
        assert!(process_alive(pid));

        let id = fixture.id(&name);
        match operation {
            "rm" => fixture.ok(&[operation, "--wait", &id]),
            _ => fixture.ok(&[operation, &id]),
        };
        wait_until("happy to exit", || !process_alive(pid));
        if operation == "stop" {
            assert_eq!(
                fixture.section(&fixture.id(&name), "usage")["executions"],
                serde_json::json!([])
            );
            assert!(log.exists());
            fixture.ok(&["rm", "--wait", &fixture.id(&name)]);
        }
        assert!(
            !log.parent().unwrap().exists(),
            "workspace run data removed"
        );
        fs::remove_file(&record).unwrap();
    }
}

#[test]
fn happy_issue_prompts_reach_claude_as_arguments_and_codex_as_its_first_message() {
    let fixture = Fixture::with_config(Some(&format!("{HAPPY_ENABLED}{WORKTREE_AT_START}")));
    let config_dir = fixture.root.path().join(".config/shoal");
    fs::create_dir_all(config_dir.join("rules")).unwrap();
    fs::write(config_dir.join("rules/worker.md"), "General {workspace}").unwrap();
    let record = install_fake_happy(&fixture);
    let server = FakeHappyServer::start(&fixture);
    log_in_to_happy(&fixture, &server);
    let title = "Fix API timeout";
    let body = "Keep the connection alive.";
    fixture.script_github(&github_issue(34, title, body));
    fixture.add_github_origin();
    for agent in ["happy-claude", "happy-codex"] {
        let output = fixture
            .command()
            .args([
                "--json",
                "start",
                "--wait",
                fixture.repo.to_str().unwrap(),
                "--base",
                "HEAD",
                "--issue",
                "34",
                "--here",
                "--agent",
                agent,
                "--",
                "--model",
                "test",
            ])
            .env("HAPPY_RECORD", &record)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        let launch: Value =
            serde_json::from_slice(output.stdout.split(|b| *b == b'\n').nth(1).unwrap()).unwrap();
        let name = launch["space"]["name"].as_str().unwrap().to_owned();
        assert_eq!(name, "Fix API timeout");
        wait_until("fake happy record", || record.exists());
        let recorded = fs::read_to_string(&record).unwrap();
        // The prompt spans lines; the record ends the NUL-separated list before `scope=`.
        let args: Vec<&str> = recorded
            .split_once("args=")
            .unwrap()
            .1
            .split_once("\nscope=")
            .unwrap()
            .0
            .split('\0')
            .collect();
        if agent == "happy-claude" {
            assert_eq!(
                args[..5],
                [
                    "claude",
                    "--happy-starting-mode",
                    "remote",
                    "--started-by",
                    "daemon"
                ]
            );
            assert!(
                args[5].contains(title) && args[5].contains(body),
                "{args:?}"
            );
            assert_eq!(args[6], "--append-system-prompt");
            assert_eq!(after_guidance(args[7]), "General 34-fix-api-timeout");
            assert_eq!(after_temp_dirs(&args[8..])[..2], ["--model", "test"]);
            assert_eq!(launch["start"]["happy_session_id"], Value::Null);
        } else {
            assert_eq!(
                args[..7],
                [
                    "codex",
                    "--happy-starting-mode",
                    "remote",
                    "--started-by",
                    "daemon",
                    "--model",
                    "test"
                ]
            );
            let session = launch["start"]["happy_session_id"].as_str().unwrap();
            let message = server.first_message(session);
            let prompt = after_guidance(&message);
            assert!(
                prompt.starts_with("General 34-fix-api-timeout\n\n"),
                "{prompt}"
            );
            for value in [title, body, "https://github.com/team/project/issues/34"] {
                assert!(prompt.contains(value), "{prompt}");
            }
        }
        let pid = launch["start"]["pid"].as_u64().unwrap() as u32;
        fixture.ok(&["rm", "--wait", &fixture.id(&name), "--yes"]);
        wait_until("happy to exit", || !process_alive(pid));
        fs::remove_file(&record).unwrap();
    }
}

struct FakeHappyServer {
    child: Child,
    url: String,
    record: PathBuf,
}

impl FakeHappyServer {
    fn start(fixture: &Fixture) -> Self {
        Self::start_with(fixture, &[])
    }

    fn rejecting_messages(fixture: &Fixture) -> Self {
        Self::start_with(fixture, &["--reject-messages"])
    }

    fn start_with(fixture: &Fixture, args: &[&str]) -> Self {
        use std::io::BufRead;
        let script = fixture.root.path().join("happy_server.py");
        fs::write(&script, include_str!("../../fixtures/happy_server.py")).unwrap();
        let record = fixture.root.path().join("happy-server.json");
        let mut child = Command::new("python3")
            .arg(&script)
            .arg(&record)
            .args(args)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut port = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut port)
            .unwrap();
        Self {
            child,
            url: format!("http://127.0.0.1:{}", port.trim()),
            record,
        }
    }

    fn state(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(&self.record).unwrap()).unwrap()
    }

    fn message(&self, session: &str, variant: &str, key: &[u8]) -> Value {
        use base64::Engine;
        let state = self.state();
        let messages = state["messages"][session].as_array().unwrap();
        assert_eq!(messages.len(), 1, "{state}");
        assert!(!messages[0]["localId"].as_str().unwrap().is_empty());
        let content = base64::engine::general_purpose::STANDARD
            .decode(messages[0]["content"].as_str().unwrap())
            .unwrap();
        shoal_core::test_support::happy_message(variant, key, &content)
    }

    fn first_message(&self, session: &str) -> String {
        let message = self.message(session, "legacy", &HAPPY_SECRET);
        message["content"]["text"].as_str().unwrap().to_owned()
    }
}

const HAPPY_SECRET: [u8; 32] = [7; 32];

/// Happy's Codex needs a login to receive its first message.
fn log_in_to_happy(fixture: &Fixture, server: &FakeHappyServer) {
    use base64::Engine;
    let home = fixture.root.path().join(".happy");
    fs::create_dir_all(&home).unwrap();
    let settings = serde_json::json!({"machineId": "machine-1", "serverUrl": server.url});
    fs::write(home.join("settings.json"), settings.to_string()).unwrap();
    let secret = base64::engine::general_purpose::STANDARD.encode(HAPPY_SECRET);
    let credentials = serde_json::json!({"token": "test-token", "secret": secret});
    fs::write(home.join("access.key"), credentials.to_string()).unwrap();
}

impl Drop for FakeHappyServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn happy_codex_prompts_are_delivered_through_a_seeded_session() {
    use base64::Engine;
    let base64 = base64::engine::general_purpose::STANDARD;
    let fixture = Fixture::with_config(Some(HAPPY_ENABLED));
    let record = install_fake_happy(&fixture);
    let server = FakeHappyServer::start(&fixture);
    let happy_home = fixture.root.path().join(".happy");
    fs::create_dir_all(&happy_home).unwrap();
    fs::write(
        happy_home.join("settings.json"),
        r#"{"machineId": "machine-1"}"#,
    )
    .unwrap();
    fs::write(happy_home.join("daemon.state.json"), "{}").unwrap();
    let key = base64.encode([7u8; 32]);
    for (variant, credentials) in [
        (
            "dataKey",
            serde_json::json!({"token": "test-token", "encryption": {"publicKey": key, "machineKey": key}}),
        ),
        (
            "legacy",
            serde_json::json!({"token": "test-token", "secret": key}),
        ),
    ] {
        fs::write(happy_home.join("access.key"), credentials.to_string()).unwrap();
        let name = format!("seeded-{}", variant.to_lowercase());
        fixture.add(&name);
        let output = fixture
            .command()
            .args([
                "--json",
                "start",
                "--in",
                &fixture.id(&name),
                "--here",
                "--agent",
                "happy-codex",
                "--prompt",
                "Check the API docs",
                "--",
                "--yolo",
            ])
            .env("HAPPY_RECORD", &record)
            .env("HAPPY_SERVER_URL", &server.url)
            // Launched from inside another seeded session: its attachment must not leak.
            .env("HAPPY_RECONNECT_SESSION_ID", "parent-session")
            .env("HAPPY_RECONNECT_ENCRYPTION_KEY", &key)
            .env("HAPPY_RECONNECT_ENCRYPTION_VARIANT", "legacy")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        let launch: Value = happy_launch(&output);
        let session_id = launch["start"]["happy_session_id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(session_id.starts_with("session-"));
        assert_eq!(launch["start"].get("prompt_file"), None, "{launch}");
        assert_eq!(launch["start"].get("prompt_delivered"), None, "{launch}");
        let state_dir = Path::new(launch["start"]["log"].as_str().unwrap())
            .parent()
            .unwrap();
        let prompts: Vec<_> = (fs::read_dir(state_dir).unwrap())
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|file| file.ends_with(".prompt.md"))
            .collect();
        assert_eq!(prompts, Vec::<String>::new());

        wait_until("fake happy record", || record.exists());
        let recorded = fs::read_to_string(&record).unwrap();
        let reconnect = recorded
            .lines()
            .find_map(|line| line.strip_prefix("reconnect="))
            .unwrap();
        let fields: Vec<&str> = reconnect.split('|').collect();
        assert_eq!(fields[0], session_id);
        assert_eq!(base64.decode(fields[1]).unwrap().len(), 32);
        assert_eq!(fields[2..], [variant, "0", "1", "1"]);
        if variant == "legacy" {
            assert_eq!(fields[1], key, "legacy sessions use the account secret");
        }
        assert!(
            recorded.contains(
                "args=codex\0--happy-starting-mode\0remote\0--started-by\0daemon\0--yolo\0\n"
            ),
            "{recorded}"
        );

        let state = server.state();
        let requests = state["requests"].as_array().unwrap();
        let created = requests
            .iter()
            .rev()
            .find(|r| r["path"] == "/v1/sessions" && r["body"]["tag"].is_string())
            .unwrap();
        assert_eq!(created["authorization"], "Bearer test-token");
        assert!(created["client"].as_str().unwrap().starts_with("shoal/"));
        let metadata = base64
            .decode(created["body"]["metadata"].as_str().unwrap())
            .unwrap();
        let sealed = &created["body"]["dataEncryptionKey"];
        if variant == "dataKey" {
            assert_eq!(metadata[0], 0);
            assert_eq!(
                base64.decode(sealed.as_str().unwrap()).unwrap().len(),
                1 + 32 + 24 + 32 + 16
            );
        } else {
            assert!(metadata.len() > 24 + 16);
            assert_eq!(*sealed, Value::Null);
        }
        assert!(requests.iter().any(|r| r["path"] == "/v2/sessions/active"));
        let session_key = base64.decode(fields[1]).unwrap();
        let message = server.message(&session_id, variant, &session_key);
        let text = message["content"]["text"].as_str().unwrap();
        assert!(text.starts_with(GUIDANCE_START), "{text}");
        assert_eq!(text.matches("Check the API docs").count(), 1, "{text}");
        assert!(
            text.contains("Check the API docs\n\nImplement this"),
            "{text}"
        );
        assert_eq!(
            message,
            serde_json::json!({
                "role": "user",
                "content": {"type": "text", "text": text},
                "meta": {"sentFrom": "shoal"},
            })
        );
        assert_eq!(
            requests
                .iter()
                .filter(|r| r["path"] == "/v1/sessions" && r["method"] == "POST")
                .count(),
            if variant == "dataKey" { 1 } else { 2 }
        );

        let pid = launch["start"]["pid"].as_u64().unwrap() as u32;
        fixture.ok(&["rm", "--wait", &fixture.id(&name)]);
        wait_until("happy to exit", || !process_alive(pid));
        fs::remove_file(&record).unwrap();
    }

    fixture.add("orphan");
    let launch_orphan = || {
        fixture
            .command()
            .args([
                "--json",
                "start",
                "--in",
                &fixture.id("orphan"),
                "--here",
                "--agent",
                "happy-codex",
            ])
            .env("HAPPY_SERVER_URL", &server.url)
            // Only the fixture directory and system tools: a real happy must not be found.
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    fixture.root.path().join("bin").display(),
                    fixture.system_path()
                ),
            )
            .output()
            .unwrap()
    };
    let happy = fixture.root.path().join("bin/happy");
    fs::remove_file(&happy).unwrap();
    let requests = server.state()["requests"].as_array().unwrap().len();
    let output = launch_orphan();
    assert!(!output.status.success(), "{}", printed(&output));
    assert_eq!(
        server.state()["requests"].as_array().unwrap().len(),
        requests
    );
    install_test_script_with_mode(&happy, "#!/nonexistent/interpreter\n", 0o700);
    let output = launch_orphan();
    assert!(!output.status.success(), "{}", printed(&output));
    let state = server.state();
    let methods: Vec<&str> = state["requests"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["path"].as_str().unwrap().starts_with("/v1/sessions"))
        .map(|r| r["method"].as_str().unwrap())
        .collect();
    assert_eq!(methods.last(), Some(&"DELETE"), "{methods:?}");
    assert_eq!(state["sessions"].as_object().unwrap().len(), 2, "{state}");
}

#[test]
fn a_happy_codex_launch_happy_cannot_seed_is_refused_before_it_starts() {
    let fixture = Fixture::with_config(Some(HAPPY_ENABLED));
    let record = install_fake_happy(&fixture);
    let server = FakeHappyServer::start(&fixture);
    fixture.add("unseeded");
    let id = fixture.id("unseeded");
    let start = || {
        let output = fixture
            .command()
            .args(["--json", "start", "--in", &id, "--here"])
            .args(["--agent", "happy-codex"])
            .env("HAPPY_RECORD", &record)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{}", printed(&output));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("logged in to Happy"), "{stderr}");
    };
    start();
    log_in_to_happy(&fixture, &server);
    let wrong = serde_json::json!({"token": "wrong", "secret": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="});
    fs::write(
        fixture.root.path().join(".happy/access.key"),
        wrong.to_string(),
    )
    .unwrap();
    start();
    assert!(!record.exists());
    let status = fixture.section(&id, "usage");
    assert_eq!(status["executions"], serde_json::json!([]), "{status}");
    assert_eq!(server.state()["sessions"], serde_json::json!({}));
}

#[test]
fn a_happy_codex_session_that_misses_its_first_message_is_stopped() {
    let fixture = Fixture::with_config(Some(HAPPY_ENABLED));
    let record = install_fake_happy(&fixture);
    let server = FakeHappyServer::rejecting_messages(&fixture);
    log_in_to_happy(&fixture, &server);
    fixture.add("undelivered");
    let id = fixture.id("undelivered");
    let output = fixture
        .command()
        .args(["--json", "start", "--in", &id, "--here"])
        .args(["--agent", "happy-codex"])
        .env("HAPPY_RECORD", &record)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(record.exists());
    wait_until("the session to stop", || {
        fixture.section(&id, "usage")["executions"] == serde_json::json!([])
    });
    let state = server.state();
    assert_eq!(state["sessions"], serde_json::json!({}), "{state}");
}

#[test]
fn setup_verifies_after_a_concurrent_happy_chat_stops() {
    let fixture = Fixture::with_config(Some(HAPPY_ENABLED));
    let record = install_fake_happy(&fixture);
    install_test_script(
        fixture.repo.join("setup.sh"),
        r#"#!/bin/sh
touch "$HOME/setup-started"
i=0
while [ ! -e "$HOME/setup-release" ]; do
  [ "$i" -lt 3000 ] || exit 99
  sleep 0.1
  i=$((i + 1))
done
"#,
    );
    commit_resource_config(&fixture.repo, "setup.command = 'setup.sh'\n");
    let setup = fixture
        .command()
        .args(
            [
                &["--json"][..],
                &support::fixture::stub_start(&[
                    fixture.repo.to_str().unwrap(),
                    "--branch",
                    "concurrent",
                ]),
            ]
            .concat(),
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_until("setup to start before the chat", || {
        fixture.root.path().join("setup-started").exists()
    });

    let started = fixture
        .command()
        .args([
            "--json",
            "start",
            "--mode",
            "chat",
            fixture.repo.to_str().unwrap(),
            "--agent",
            "happy-claude",
        ])
        .env("HAPPY_RECORD", &record)
        .output()
        .unwrap();
    assert!(started.status.success(), "{}", printed(&started));
    let started = String::from_utf8_lossy(&started.stdout);
    let started: Value = serde_json::from_str(started.lines().last().unwrap()).unwrap();
    wait_until("the Happy fixture to publish its launch", || {
        record.exists()
    });
    let stopped = Command::new("kill")
        .arg(started["start"]["pid"].to_string())
        .status()
        .unwrap();
    assert!(stopped.success());
    wait_until("the daemon to record the chat stopped", || {
        !support::runs(&fixture.ok(&["list", "--no-worktree"])[0])
    });
    fs::write(fixture.root.path().join("setup-release"), "").unwrap();
    let output = setup.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let workspace: Value = support::fixture::first_json(&output.stdout);
    assert_eq!(workspace["state"], "ready");
}

#[test]
fn happy_chats_get_the_agent_token_helper_for_git() {
    let fixture = Fixture::with_config(Some(&format!(
        "{HAPPY_ENABLED}[machine.forges.\"git.example.com\"]\ntype = \"forgejo\"\nagent_token = \"agenttoken\"\n"
    )));
    let record = install_fake_happy(&fixture);
    let repo = fixture.repo.to_str().unwrap();

    let output = fixture
        .command()
        .args([
            "--json",
            "start",
            "--mode",
            "chat",
            repo,
            "--agent",
            "happy-claude",
        ])
        .env("HAPPY_RECORD", &record)
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", printed(&output));
    wait_until("fake happy record", || record.exists());
    let recorded = fs::read_to_string(&record).unwrap();
    let git_config = recorded
        .split_once("git_config=")
        .unwrap()
        .1
        .trim_end_matches('\n');
    let helpers: Vec<_> = git_config
        .split('\0')
        .filter_map(|entry| entry.strip_prefix("credential.https://git.example.com.helper="))
        .collect();
    assert_eq!(helpers.len(), 2, "{recorded}");
    assert_eq!(helpers[0], "");
    assert!(
        helpers[1].ends_with(" internal git-credential"),
        "{recorded}"
    );
}

#[test]
fn happy_chats_run_detached_in_the_checkout_while_their_session_lives() {
    let fixture = Fixture::with_config(Some(HAPPY_ENABLED));
    let record = install_fake_happy(&fixture);
    let server = FakeHappyServer::start(&fixture);
    log_in_to_happy(&fixture, &server);
    let repo = fixture.repo.to_str().unwrap();
    let checkout = fs::canonicalize(&fixture.repo).unwrap();
    let rex_bin = fixture.root.path().join("rex-bin");
    install_test_script(rex_bin.join("rex"), "#!/bin/sh\nexit 9\n");
    let chat = |agent: &str| {
        let _ = fs::remove_file(&record);
        let output = fixture
            .command()
            .args([
                "--json", "start", "--mode", "chat", repo, "--agent", agent, "--", "--model",
                "test",
            ])
            .env("HAPPY_RECORD", &record)
            .env("REX_BLOCK", "block:caller")
            .env("REX_BIN_DIR", &rex_bin)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", printed(&output));
        let started = String::from_utf8_lossy(&output.stdout);
        let started: Value = serde_json::from_str(started.lines().last().unwrap()).unwrap();
        wait_until("fake happy record", || record.exists());
        (started, fs::read_to_string(&record).unwrap())
    };
    let args = |recorded: &str| -> Vec<String> {
        recorded
            .split_once("args=")
            .unwrap()
            .1
            .split_once("\nscope=")
            .unwrap()
            .0
            .split('\0')
            .filter(|arg| !arg.is_empty())
            .map(str::to_owned)
            .collect()
    };

    let (started, recorded) = chat("happy-claude");
    let chat_record = &started["space"];
    assert_eq!(chat_record["agent"], "happy-claude");
    assert_eq!(chat_record.get("origin"), None, "{chat_record}");
    assert_eq!(chat_record["name"], CHAT_NAME);
    assert!(
        recorded.contains(&format!("cwd={}\n", checkout.display())),
        "{recorded}"
    );
    assert!(
        recorded.contains(&format!("space={}\n", chat_record["id"].as_str().unwrap())),
        "{recorded}"
    );
    assert!(recorded.contains("stdin=eof\nstdout=notty"), "{recorded}");
    let claude = args(&recorded);
    assert_eq!(
        claude[..5],
        [
            "claude",
            "--happy-starting-mode",
            "remote",
            "--started-by",
            "daemon"
        ]
    );
    assert_eq!(claude[5], "--append-system-prompt");
    assert!(
        claude[6].contains(checkout.to_str().unwrap()),
        "{}",
        claude[6]
    );
    assert_eq!(after_temp_dirs(&claude[7..]), ["--model", "test"]);
    assert_eq!(started["start"]["happy_session_id"], Value::Null);
    let pid = started["start"]["pid"].as_u64().unwrap();
    let mut running = chat_record.clone();
    running["space_state"]["agent"] = serde_json::json!({"state": "running"});
    running["space_state"]["retention"] = serde_json::json!([{"claim": "agent_running"}]);
    running["controls"] = serde_json::json!(true);
    assert_eq!(
        fixture.ok(&["list", "--no-worktree"]),
        serde_json::json!([running])
    );
    let log = PathBuf::from(started["start"]["log"].as_str().unwrap());
    wait_until("the session's output", || {
        fs::read_to_string(&log).is_ok_and(|output| output.contains("hello from happy"))
    });

    let (started, recorded) = chat("happy-codex");
    assert_eq!(started["space"]["name"], CHAT_NAME);
    assert_eq!(
        args(&recorded),
        [
            "codex",
            "--happy-starting-mode",
            "remote",
            "--started-by",
            "daemon",
            "--model",
            "test"
        ]
    );
    let message = server.first_message(started["start"]["happy_session_id"].as_str().unwrap());
    assert!(message.contains(checkout.to_str().unwrap()), "{message}");

    for pid in [pid, started["start"]["pid"].as_u64().unwrap()] {
        Command::new("kill").arg(pid.to_string()).status().unwrap();
    }
    wait_until("the chats to stop", || {
        let chats = fixture.ok(&["list", "--no-worktree"]);
        let chats = chats.as_array().unwrap();
        !chats.is_empty() && chats.iter().all(|chat| !support::runs(chat))
    });
}

fn happy_launch(output: &Output) -> Value {
    assert!(output.status.success(), "{}", printed(output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let launch: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert!(
        launch["start"].get("happy_daemon_recorded").is_some(),
        "{stdout}"
    );
    launch
}

#[test]
fn a_start_without_a_terminal_hands_a_happy_agent_over_here() {
    let fixture = Fixture::with_config(Some(&format!("{UNLIMITED_AGENTS}{HAPPY_ENABLED}")));
    let record = install_fake_happy(&fixture);
    let server = FakeHappyServer::start(&fixture);
    log_in_to_happy(&fixture, &server);
    let path = fixture.restricted_path(&fixture.root.path().join("bin"));
    let repo = fixture.repo.to_str().unwrap();
    let start = |args: &[&str]| {
        fixture
            .command()
            .args(["--json", "start", "--wait", repo])
            .args(args)
            .args(["--agent", "happy-codex"])
            .env("HAPPY_RECORD", &record)
            .env("PATH", &path)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    happy_launch(&start(&["--branch", "placed"]));
    fixture.add("existing");
    let existing = fixture
        .command()
        .args(["--json", "start", "--in", &fixture.id("existing")])
        .args(["--agent", "happy-codex"])
        .env("HAPPY_RECORD", &record)
        .env("PATH", &path)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    happy_launch(&existing);
    fixture.ok(&["stop", &fixture.id("existing")]);
    fixture.add("unfinished");
    let unfinished = fixture.id("unfinished");
    let blocked = start(&["--branch", "next", "--add-blocker", &unfinished]);
    assert!(blocked.status.success(), "{}", printed(&blocked));
    let stdout = String::from_utf8_lossy(&blocked.stdout);
    let entry: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert!(
        entry["blockers"]
            .as_array()
            .unwrap()
            .contains(&Value::String(format!("unfinished ({unfinished})"))),
        "{stdout}"
    );
    fixture.ok(&["stop", &fixture.id("placed")]);
    fixture.ok(&["stop", &fixture.id("next")]);
}

#[test]
fn a_start_without_a_terminal_admits_a_happy_agent_before_it_opens_here() {
    let fixture = Fixture::with_config(Some(&format!(
        "machine.max_heavy_agents = 1\n{NO_HOST}{HAPPY_ENABLED}[agents.profiles.waiter]\ncommand = ['sh', '-c', 'trap \"exit 0\" TERM; while :; do sleep 1; done']\n"
    )));
    let record = install_fake_happy(&fixture);
    let server = FakeHappyServer::start(&fixture);
    log_in_to_happy(&fixture, &server);
    let repo = fixture.repo.to_str().unwrap();
    let mut first = fixture
        .command()
        .args([
            "start", "--wait", repo, "--branch", "first", "--here", "--agent", "waiter",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_until("the first agent start", || {
        (fixture.ok(&["list"]).as_array().unwrap().iter())
            .any(|workspace| workspace["name"] == "first" && support::runs(workspace))
            && support::queued_entries(fixture.ok(&["queue"])) == serde_json::json!([])
    });
    let output = fixture
        .command()
        .args([
            "--json",
            "start",
            "--wait",
            repo,
            "--branch",
            "happy",
            "--agent",
            "happy-codex",
        ])
        .env("HAPPY_RECORD", &record)
        .env(
            "PATH",
            fixture.restricted_path(&fixture.root.path().join("bin")),
        )
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let entry: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert_eq!(entry["state"], "queued", "{stdout}");
    assert!(!record.exists());
    assert_eq!(
        support::queued_entries(fixture.ok(&["queue"]))[0]["space_id"],
        fixture.id("happy").as_str()
    );
    let cleanup = fixture.section(&fixture.id("happy"), "cleanup");
    assert_eq!(cleanup["reason"]["reason"], "queued_agent", "{cleanup}");
    fixture.ok(&["rm", "--wait", &fixture.id("first"), "--yes"]);
    first.wait().unwrap();
    let happy = fixture.id("happy");
    let kinds = || -> Vec<String> {
        (fixture.ok(&["alert", "list"]).as_array().unwrap().iter())
            .filter(|alert| alert["space_id"] == happy.as_str() || alert["space"] == "happy")
            .map(|alert| alert["kind"].as_str().unwrap().to_owned())
            .collect()
    };
    let kinds = wait_for("the queued Happy agent's start", || {
        let kinds = kinds();
        kinds
            .iter()
            .any(|kind| kind == "agent_exited" || kind == "queue_failed")
            .then_some(kinds)
    });
    assert!(
        !kinds.iter().any(|kind| kind == "queue_failed"),
        "{kinds:?}"
    );
    fixture.ok(&["stop", &fixture.id("happy")]);
}

#[test]
fn a_happy_chat_whose_start_fails_keeps_its_failed_launch() {
    let fixture = Fixture::with_config(Some(HAPPY_ENABLED));
    let record = install_fake_happy(&fixture);
    let _server = FakeHappyServer::start(&fixture);
    let repo = fixture.repo.to_str().unwrap();

    let output = fixture
        .command()
        .args([
            "--json",
            "start",
            "--mode",
            "chat",
            repo,
            "--agent",
            "happy-codex",
        ])
        .env("HAPPY_RECORD", &record)
        .output()
        .unwrap();

    assert!(!output.status.success(), "{}", printed(&output));
    let chats = fixture.ok(&["list", "--no-worktree"]);
    let [chat] = chats.as_array().unwrap().as_slice() else {
        panic!("{chats}");
    };
    let queue = support::queued_entries(fixture.ok(&["queue"]));
    let failed: Vec<_> = (queue.as_array().unwrap().iter())
        .filter(|entry| entry["state"] == "failed")
        .map(|entry| entry["space_id"].clone())
        .collect();
    assert_eq!(failed, [chat["id"].clone()], "{queue}");
}
