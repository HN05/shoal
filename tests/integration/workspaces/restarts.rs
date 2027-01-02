use super::chats::start_test_chat;
use super::zmx::{wait_zmx_sessions_ended, zmx_calls};
use super::*;
use serde_json::json;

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

    let restarted = fixture.ok(&["restart", &fixture.id("renewed"), "--now"]);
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

/// Each launch counts itself in `launches`, leaves its arguments in
/// `args-<number>` and reports the session it resumes or one of its own, then
/// each state written to `report`.
const COUNTED_AGENT: &str = r#"n=$(($(cat "$HOME/launches" 2>/dev/null || echo 0) + 1))
session="session-$n"
resumes=
for arg in "$@"; do
    [ -z "$resumes" ] || session=$arg
    resumes=
    [ "$arg" != --resume ] || resumes=1
done
printf '%s\n' "$@" > "$HOME/args-$n"
printf '{"session_id":"%s"}' "$session" | 'SHOAL' internal agent-state idle >/dev/null || exit 3
echo "$n" > "$HOME/launches"
trap 'exit 0' TERM
while :; do
    if [ -e "$HOME/report" ]; then
        printf '{"session_id":"%s"}' "$session" | 'SHOAL' internal agent-state "$(cat "$HOME/report")" >/dev/null || exit 4
        rm "$HOME/report"
    fi
    sleep 0.1
done
"#;

/// The arguments of an agent's launch, once it has reported its session.
fn counted_launch(home: &Path, number: usize) -> String {
    wait_until("the agent's launch", || {
        let launches = fs::read_to_string(home.join("launches")).unwrap_or_default();
        launches.trim() == number.to_string()
    });
    fs::read_to_string(home.join(format!("args-{number}"))).unwrap()
}

fn report_state(home: &Path, state: &str) {
    fs::write(home.join("next-report"), state).unwrap();
    fs::rename(home.join("next-report"), home.join("report")).unwrap();
    wait_until("the agent's report", || !home.join("report").exists());
}

#[test]
fn a_restart_waits_for_the_turn_until_it_ends_or_another_replaces_it() {
    let mut fixture = Fixture::with_config(Some(&format!(
        "{UNLIMITED_AGENTS}[agents.profiles.claude]\ncommand = ['sh', './agent.sh']\n",
    )));
    let home = fixture.root.path().to_owned();
    install_test_script(home.join("bin/zmx"), PASSTHROUGH_ZMX);
    let workspace = fixture.add("busy");
    let path = Path::new(workspace["path"].as_str().unwrap()).to_owned();
    fs::write(
        path.join("agent.sh"),
        COUNTED_AGENT.replace("SHOAL", support::shoal_binary()),
    )
    .unwrap();
    let busy = fixture.id("busy");
    let mut agent = fixture
        .command()
        .args(["start", "--in", &busy, "--here", "--agent", "claude"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    counted_launch(&home, 1);
    let restart =
        |fixture: &Fixture, args: &[&str]| fixture.ok(&[&["restart", &busy][..], args].concat());
    let waits_for_turn = |answer: &Value| {
        assert_eq!(answer["restarted"], json!([]), "{answer}");
        assert_eq!(answer["pending"][0]["waits"]["kind"], "turn", "{answer}");
    };
    let task = json!({"fresh": true, "prompt": "Check disk usage"});

    report_state(&home, "working");
    let mut asked = fixture
        .command()
        .args(["--json", "restart", &busy, "--fresh", "--prompt", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut asked.stdin.take().unwrap(), b"Check disk usage").unwrap();
    let asked = asked.wait_with_output().unwrap();
    assert!(asked.status.success(), "{}", printed(&asked));
    waits_for_turn(&serde_json::from_slice(&asked.stdout).unwrap());

    fixture.restart();
    wait_until("the agent to reattach", || {
        let executions = fixture.section(&busy, "usage")["executions"].clone();
        (executions.as_array().unwrap().iter()).any(|execution| execution["state"] == "running")
    });
    report_state(&home, "waiting");
    let ordinary = restart(&fixture, &[]);
    waits_for_turn(&ordinary);
    assert_eq!(ordinary["pending"][0]["superseded"], task, "{ordinary}");
    let cancelled = restart(&fixture, &["--cancel"]);
    assert_eq!(cancelled["cancelled"][0]["space"], "busy", "{cancelled}");
    let none = restart(&fixture, &["--cancel"]);
    assert_eq!(none["unrecorded"][0]["space"], "busy", "{none}");

    report_state(&home, "working");
    waits_for_turn(&restart(
        &fixture,
        &["--fresh", "--prompt", "Check disk usage"],
    ));
    report_state(&home, "idle");
    let fresh = counted_launch(&home, 2);
    assert!(!fresh.contains("--resume"), "{fresh}");
    assert!(fresh.contains("Check disk usage"), "{fresh}");
    agent.wait().unwrap();

    report_state(&home, "working");
    waits_for_turn(&restart(
        &fixture,
        &["--fresh", "--prompt", "Check disk usage"],
    ));
    let interrupted = restart(&fixture, &["--now"]);
    let [restarted] = interrupted["restarted"].as_array().unwrap().as_slice() else {
        panic!("expected one restarted agent: {interrupted}");
    };
    assert_eq!(restarted["superseded"], task, "{interrupted}");
    let resumed = counted_launch(&home, 3);
    assert!(resumed.contains("--resume\nsession-2\n"), "{resumed}");
    assert!(!resumed.contains("Check disk usage"), "{resumed}");

    fixture.ok(&["stop", &busy]);
    wait_zmx_sessions_ended(&home);
}

#[test]
fn a_fresh_restart_leaves_the_conversation_behind_and_gives_its_prompt_once() {
    let fixture = Fixture::with_config(Some(
        "[agents.profiles.claude]\ncommand = ['sh', './chat-agent.sh']\n",
    ));
    let home = fixture.root.path().to_owned();
    fs::write(
        fixture.repo.join("chat-agent.sh"),
        COUNTED_AGENT.replace("SHOAL", support::shoal_binary()),
    )
    .unwrap();
    install_test_script(home.join("bin").join("zmx"), terminal_zmx());
    let launched = |number| counted_launch(&home, number);
    let talk = || fixture.id("talk");
    let restart = |args: &[&str]| {
        let restarted = fixture.ok(&[&["restart", &talk()][..], args].concat());
        assert_eq!(restarted["restarted"][0]["space"], "talk", "{restarted}");
    };
    let mut first = String::new();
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
                    "--prompt",
                    "The first task",
                ]),
                "",
            )
        });
        first = launched(1);
        restart(&["--fresh", "--prompt", "Check disk usage"]);
        let (output, transcript) = chat.join().unwrap();
        assert!(
            output.status.success(),
            "{}\n{transcript}",
            printed(&output)
        );
    });
    assert!(first.contains("The first task"), "{first}");
    let fresh = launched(2);
    assert!(!fresh.contains("--resume"), "{fresh}");
    assert!(!fresh.contains("The first task"), "{fresh}");
    assert!(fresh.contains("Check disk usage"), "{fresh}");

    restart(&[]);
    let resumed = launched(3);
    assert!(resumed.contains("--resume\nsession-2\n"), "{resumed}");
    assert!(!resumed.contains("Check disk usage"), "{resumed}");

    restart(&["--prompt", "Check the logs"]);
    let prompted = launched(4);
    assert!(prompted.contains("--resume\nsession-2\n"), "{prompted}");
    assert!(prompted.contains("Check the logs"), "{prompted}");

    for number in [5, 6] {
        restart(&["--fresh"]);
        let cleared = launched(number);
        for earlier in ["--resume", "Check", "The first task"] {
            assert!(!cleared.contains(earlier), "{cleared}");
        }
    }

    let sessions = fixture.section(&talk(), "sessions");
    let listed: Vec<_> = (sessions["transcripts"].as_array().unwrap().iter())
        .map(|listed| {
            (
                listed["session"].as_str().unwrap(),
                listed["current"] == true,
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("session-6", true),
            ("session-5", false),
            ("session-2", false),
            ("session-1", false)
        ],
        "{sessions}"
    );
    fixture.ok(&["rm", "--wait", &talk(), "--yes"]);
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
        fixture.ok(&[&["restart", &fixture.id("narrowed"), "--now"][..], args].concat());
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
    let output = fixture.run(&["restart", &fixture.id("child"), "--now"]);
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
    let output = parent.run(fixture, &["restart", &fixture.id("other")]);
    assert!(!output.status.success(), "{}", printed(&output));

    let restarted = parent.ok(fixture, &["restart", "--all", "--now"]);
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
