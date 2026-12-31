use super::chats::start_test_chat;
use super::zmx::{wait_zmx_sessions_ended, zmx_calls};
use super::*;

#[test]
fn restart_starts_the_agent_in_a_new_wrapper_where_the_old_one_could_not() {
    let fixture = Fixture::with_config(Some(&format!(
        "{UNLIMITED_AGENTS}[agents.profiles.claude]\ncommand = ['sh', './agent.sh']\nresume_command = ['sh', './resume.sh']\n"
    )));
    install_test_script(fixture.root.path().join("bin/zmx"), PASSTHROUGH_ZMX);
    let workspace = fixture.add("renewed");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    install_fake_agent(&path);
    fs::write(
        path.join("resume.sh"),
        "if [ -n \"$BROKEN_TREE\" ]; then exit 1; fi\n\
         trap 'exit 0' TERM\ntouch restored\nwhile :; do sleep 1; done\n",
    )
    .unwrap();
    let mut agent = Running {
        fixture: &fixture,
        workspace: "renewed",
        path: path.clone(),
        agent: fixture
            .command()
            .env("BROKEN_TREE", "1")
            .args([
                "start",
                "--in",
                &fixture.id("renewed"),
                "--here",
                "--agent",
                "claude",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    };
    wait_until("agent to start", || path.join("agent-started").exists());
    let old = wait_registered_execution(&fixture, "renewed")["id"].clone();

    let restarted = fixture.ok(&["restart", &fixture.id("renewed")]);
    let [agent_restarted] = restarted["restarted"].as_array().unwrap().as_slice() else {
        panic!("expected one restarted agent: {restarted}");
    };
    assert_eq!(agent_restarted["space"], "renewed", "{restarted}");
    assert_eq!(agent_restarted["agent"], "claude", "{restarted}");
    assert_eq!(agent_restarted["place"]["host"], "zmx", "{restarted}");
    wait_until("agent to restore", || path.join("restored").exists());
    assert!(
        try_wait_for(|| agent.agent.try_wait().unwrap()).is_some(),
        "the old wrapper still runs"
    );
    let new = wait_registered_execution(&fixture, "renewed")["id"].clone();
    assert_ne!(new, old);
    let alerts = fixture.ok(&["alert", "list"]);
    let exits = alerts.as_array().into_iter().flatten();
    assert!(
        exits
            .into_iter()
            .all(|alert| alert["kind"] != "agent_exited"),
        "{alerts}"
    );
    fixture.ok(&["stop", &fixture.id("renewed")]);
    wait_zmx_sessions_ended(fixture.root.path());
}

#[test]
fn restart_restores_a_chat_in_a_new_place() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.claude]\ncommand = ['sh', './chat-agent.sh']\n",
    ));
    let home = fixture.root.path().to_owned();
    fs::write(
        fixture.repo.join("chat-agent.sh"),
        format!(
            "printf '%s\\n' \"$@\" > \"$HOME/chat-args\"\n\
             printf '{{\"session_id\":\"chat-session\"}}' | '{}' internal agent-state idle >/dev/null || exit 3\n\
             case \" $* \" in *' --resume '*) echo resumed in its place; touch \"$HOME/chat-restored\";; *) touch \"$HOME/chat-started\";; esac\n\
             trap 'exit 0' TERM\n\
             while :; do sleep 1; done\n",
            support::shoal_binary()
        ),
    )
    .unwrap();
    install_test_script(home.join("bin").join("zmx"), terminal_zmx());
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

        let restarted = fixture.ok(&["restart", &fixture.id("talk")]);
        assert_eq!(
            restarted["restarted"],
            serde_json::json!([{
                "space": "talk",
                "agent": "claude",
                "place": {"host": "zmx", "place": "talk", "owned": true},
            }]),
            "{restarted}"
        );
        let (output, transcript) = chat.join().unwrap();
        assert!(
            output.status.success(),
            "{}\n{transcript}",
            printed(&output)
        );
    });
    wait_until("chat restored", || home.join("chat-restored").exists());
    let args = fs::read_to_string(home.join("chat-args")).unwrap();
    assert!(args.contains("--resume\nchat-session\n"), "{args}");
    wait_until("the place to show the agent's output", || {
        let shown = fs::read_to_string(home.join("zmx-talk.log")).unwrap_or_default();
        shown.contains("resumed in its place")
    });
    let calls = zmx_calls(&fixture);
    let sent = (calls.iter())
        .find(|call| call.starts_with(&["send".into(), "talk".into()]))
        .unwrap();
    let words: Vec<_> = sent[2].split(' ').collect();
    let ran = words.iter().position(|word| *word == "--ran").unwrap() + 1;
    assert!(
        !Path::new(words[ran].trim_matches('\'')).exists(),
        "{sent:?}"
    );
    let chats = fixture.ok(&["list", "--no-worktree"]);
    assert_eq!(chats[0]["restore"], Value::Null, "{chats}");
    fixture.ok(&["rm", "--wait", &fixture.id("talk"), "--yes"]);
    wait_zmx_sessions_ended(&home);
}

#[test]
fn restart_gives_a_workspaces_agent_permissions() {
    let fixture = parent_fixture();
    let workspace = fixture.add("narrowed");
    let running = Running::start(&fixture, "narrowed", &workspace);
    let first = wait_registered_execution(&fixture, "narrowed")["id"].clone();
    let output = fixture.run(&[
        "restart",
        &fixture.id("narrowed"),
        "--permission",
        "pushes=propose",
    ]);
    assert!(!output.status.success(), "{}", printed(&output));
    assert!(!running.path.join("restored").exists());
    assert_eq!(wait_registered_execution(&fixture, "narrowed")["id"], first);

    let propose = serde_json::json!({"push": "propose"});
    let wider = serde_json::json!({"push": "propose", "merge": "direct"});
    let steps = [
        (&["--permission", "push=propose"][..], &propose),
        (&["--permission", "merge=direct"][..], &wider),
        (&[][..], &wider),
    ];
    for (args, given) in steps {
        let _ = fs::remove_file(running.path.join("restored"));
        fixture.ok(&[&["restart", &fixture.id("narrowed")][..], args].concat());
        wait_until("agent to restore", || {
            running.path.join("restored").exists()
        });
        let status = fixture.space(&fixture.id("narrowed"));
        assert_eq!(&status["narrowing"], given, "{args:?}: {status}");
    }
    let status = fixture.section(&fixture.id("narrowed"), "permissions");
    assert_eq!(
        status["permissions"]["merge"]["value"], "direct",
        "{status}"
    );
    drop(running);
    wait_zmx_sessions_ended(fixture.root.path());
}

#[test]
fn restart_gives_a_chats_agent_permissions() {
    let fixture = parent_fixture();
    let home = fixture.root.path().to_owned();
    let restored = home.join("chat-restored");
    let narrowing = || fixture.ok(&["list", "--no-worktree"])[0]["narrowing"].clone();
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
        let output = fixture.run(&[
            "restart",
            &fixture.id("talk"),
            "--permission",
            "pushes=propose",
        ]);
        assert!(!output.status.success(), "{}", printed(&output));
        assert_eq!(
            fixture.ok(&["list", "--no-worktree"])[0]["restore"],
            Value::Null
        );
        fixture.ok(&[
            "restart",
            &fixture.id("talk"),
            "--permission",
            "push=propose",
        ]);
        let (output, transcript) = chat.join().unwrap();
        assert!(
            output.status.success(),
            "{}\n{transcript}",
            printed(&output)
        );
    });
    wait_until("chat restored", || restored.exists());
    assert_eq!(narrowing(), serde_json::json!({"push": "propose"}));

    let wider = serde_json::json!({"push": "propose", "api_writes": "direct"});
    fs::remove_file(&restored).unwrap();
    fixture.ok(&[
        "restart",
        &fixture.id("talk"),
        "--permission",
        "api_writes=direct",
    ]);
    wait_until("chat restored again", || restored.exists());
    assert_eq!(narrowing(), wider);
    fs::remove_file(&restored).unwrap();
    fixture.ok(&["restart", &fixture.id("talk")]);
    wait_until("chat restored a third time", || restored.exists());
    assert_eq!(narrowing(), wider);
    fixture.ok(&["rm", "--wait", &fixture.id("talk"), "--yes"]);
    wait_zmx_sessions_ended(&home);
}

#[test]
fn a_workspaces_agent_restarts_the_agents_below_its_workspace() {
    let fixture = parent_fixture();
    fixture.add("parent");
    restarts_the_agents_below(&fixture, &Parent::Workspace("parent"));
}

#[test]
fn a_chats_agent_restarts_the_agents_below_its_chat() {
    let fixture = parent_fixture();
    let (mut agent, id) = start_test_chat(&fixture, "planning");
    let started = fixture.root.path().join("chat-started");
    wait_until("the parent chat started", || started.exists());
    let parent = Parent::chat(&fixture, "planning", id);
    restarts_the_agents_below(&fixture, &parent);
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn a_workspaces_agent_resumes_the_chats_below() {
    let fixture = parent_fixture();
    fixture.add("parent");
    resumes_the_chats_below(&fixture, &Parent::Workspace("parent"));
}

#[test]
fn a_chats_agent_resumes_the_chats_below() {
    let fixture = parent_fixture();
    let (mut agent, id) = start_test_chat(&fixture, "planning");
    let started = fixture.root.path().join("chat-started");
    wait_until("the parent chat started", || started.exists());
    let parent = Parent::chat(&fixture, "planning", id);
    resumes_the_chats_below(&fixture, &parent);
    agent.kill().unwrap();
    agent.wait().unwrap();
}

#[test]
fn a_workspaces_agent_resumes_the_agents_below_whoever_stopped_them() {
    let fixture = parent_fixture();
    fixture.add("parent");
    let parent = Parent::Workspace("parent");
    let home = fixture.root.path().to_owned();
    let zmx = home.join("bin/zmx");
    let repo = fixture.repo.to_str().unwrap();
    let child = fixture.started(&[
        repo,
        "--branch",
        "child",
        "--parent",
        &fixture.id(parent.name()),
    ]);
    let agent = Running::start(&fixture, "child", &child);
    let restored = agent.path.join("restored");
    install_test_script(&zmx, "#!/bin/sh\nexit 1\n");
    let output = fixture.run(&["restart", &fixture.id("child")]);
    assert!(!output.status.success(), "{}", printed(&output));
    install_test_script(&zmx, terminal_zmx());

    parent.ok(&fixture, &["resume", &fixture.id("child")]);
    wait_until("the parent's restore", || restored.exists());
    fixture.ok(&["stop", &fixture.id("child")]);
    drop(agent);
    wait_zmx_sessions_ended(&home);
}

pub(super) fn parent_fixture() -> Fixture {
    let fixture = Fixture::with_config(Some(&format!(
        "{UNLIMITED_AGENTS}[agents.profiles.claude]\ncommand = ['sh', './agent.sh']\nresume_command = ['sh', './resume.sh']\n"
    )));
    install_test_script(fixture.root.path().join("bin/zmx"), terminal_zmx());
    fs::write(
        fixture.repo.join("agent.sh"),
        format!(
            "printf '{{\"session_id\":\"chat-session\"}}' | '{}' internal agent-state idle >/dev/null || exit 3\n\
             case \" $* \" in *' --resume '*) touch \"$HOME/chat-restored\";; *) touch \"$HOME/chat-started\";; esac\n\
             trap 'exit 0' TERM\n\
             while :; do sleep 1; done\n",
            support::shoal_binary()
        ),
    )
    .unwrap();
    fs::write(
        fixture.repo.join("resume.sh"),
        "exec sh ./agent.sh --resume \"$@\"\n",
    )
    .unwrap();
    fixture
}

pub(super) enum Parent {
    Workspace(&'static str),
    Chat {
        name: &'static str,
        id: String,
        token: String,
    },
}

impl Parent {
    pub(super) fn chat(fixture: &Fixture, name: &'static str, id: String) -> Self {
        let scope = fixture.request(serde_json::json!({"issue_scope": {"space": id}}));
        let token = scope["data"].as_str().unwrap().to_owned();
        Self::Chat { name, id, token }
    }

    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::Workspace(name) | Self::Chat { name, .. } => name,
        }
    }

    pub(super) fn run(&self, fixture: &Fixture, args: &[&str]) -> Output {
        match self {
            Self::Workspace(name) => scoped_command(fixture, name, args),
            Self::Chat { id, token, .. } => fixture
                .command()
                .env("SHOAL_SPACE", id)
                .env("SHOAL_SCOPE_TOKEN", token)
                .arg("--json")
                .args(args)
                .stdin(Stdio::null())
                .output()
                .unwrap(),
        }
    }

    pub(super) fn ok(&self, fixture: &Fixture, args: &[&str]) -> Value {
        let output = self.run(fixture, args);
        assert!(output.status.success(), "{args:?}: {}", printed(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

fn restarts_the_agents_below(fixture: &Fixture, parent: &Parent) {
    let home = fixture.root.path().to_owned();
    let repo = fixture.repo.to_str().unwrap();
    let child = fixture.started(&[
        repo,
        "--branch",
        "child",
        "--parent",
        &fixture.id(parent.name()),
    ]);
    fixture.add("other");
    let mut agent = Running::start(fixture, "child", &child);
    for refused in [parent.name(), "other"] {
        let output = parent.run(fixture, &["restart", &fixture.id(refused)]);
        assert!(!output.status.success(), "{refused}: {}", printed(&output));
    }

    let restarted = parent.ok(fixture, &["restart", "--all"]);
    assert_eq!(
        restarted["restarted"].as_array().unwrap().len(),
        1,
        "{restarted}"
    );
    assert_eq!(restarted["restarted"][0]["space"], "child", "{restarted}");
    wait_until("agent to restore", || agent.path.join("restored").exists());
    assert!(
        try_wait_for(|| agent.agent.try_wait().unwrap()).is_some(),
        "the old wrapper still runs"
    );

    let _ = fs::remove_file(home.join("chat-started"));
    std::thread::scope(|scope| {
        let chat = scope.spawn(|| {
            fixture.interactive_command(
                fixture.command().current_dir(&fixture.repo).args([
                    "start",
                    "--mode",
                    "chat",
                    "--here",
                    "--agent",
                    "claude",
                    "--name",
                    "talk",
                    "--parent",
                    &fixture.id(parent.name()),
                ]),
                "",
            )
        });
        wait_until("chat started", || home.join("chat-started").exists());
        let restarted = parent.ok(fixture, &["restart", &fixture.id("talk")]);
        assert_eq!(restarted["restarted"][0]["space"], "talk", "{restarted}");
        let (output, transcript) = chat.join().unwrap();
        assert!(
            output.status.success(),
            "{}\n{transcript}",
            printed(&output)
        );
    });
    wait_until("chat restored", || home.join("chat-restored").exists());
    fixture.ok(&["rm", "--wait", &fixture.id("talk"), "--yes"]);
    drop(agent);
    wait_zmx_sessions_ended(&home);
}

/// Its message tells these failures from others in the daemon's log.
const FAILING_ZMX: &str = "#!/bin/sh\necho 'zmx fails in this test' >&2\nexit 1\n";

fn resumes_the_chats_below(fixture: &Fixture, parent: &Parent) {
    let home = fixture.root.path().to_owned();
    let zmx = home.join("bin/zmx");
    let restored = home.join("chat-restored");
    let _ = fs::remove_file(home.join("chat-started"));
    std::thread::scope(|scope| {
        let chat = scope.spawn(|| {
            fixture.interactive_command(
                fixture.command().current_dir(&fixture.repo).args([
                    "start",
                    "--mode",
                    "chat",
                    "--here",
                    "--agent",
                    "claude",
                    "--name",
                    "talk",
                    "--parent",
                    &fixture.id(parent.name()),
                ]),
                "",
            )
        });
        wait_until("chat started", || home.join("chat-started").exists());
        install_test_script(&zmx, FAILING_ZMX);
        let output = fixture.run(&["restart", &fixture.id("talk")]);
        assert!(!output.status.success(), "{}", printed(&output));
        chat.join().unwrap();
    });
    install_test_script(&zmx, terminal_zmx());
    let resumed = parent.ok(fixture, &["resume", &fixture.id("talk")]);
    assert_eq!(resumed["queued"][0]["name"], "talk", "{resumed}");
    wait_until("the parent's restore", || restored.exists());
    fixture.ok(&["rm", "--wait", &fixture.id("talk"), "--yes"]);
    wait_zmx_sessions_ended(&home);
}

/// A test that fails first leaves nothing running.
struct Running<'a> {
    fixture: &'a Fixture,
    workspace: &'a str,
    path: PathBuf,
    agent: Child,
}

impl<'a> Running<'a> {
    fn start(fixture: &'a Fixture, workspace: &'a str, started: &Value) -> Self {
        let path = PathBuf::from(started["path"].as_str().unwrap());
        install_fake_agent(&path);
        fs::write(path.join("resume.sh"), fake_agent_script("restored")).unwrap();
        let agent = fixture
            .command()
            .args([
                "start",
                "--in",
                &fixture.id(workspace),
                "--here",
                "--agent",
                "claude",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let running = Self {
            fixture,
            workspace,
            path,
            agent,
        };
        wait_until("agent to start", || {
            running.path.join("agent-started").exists()
        });
        wait_registered_execution(fixture, workspace);
        running
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let _ = (self.fixture.command())
            .args(["stop", &self.fixture.id(self.workspace)])
            .output();
        if try_wait_for(|| self.agent.try_wait().ok().flatten()).is_none() {
            let _ = self.agent.kill();
            let _ = self.agent.wait();
        }
    }
}
