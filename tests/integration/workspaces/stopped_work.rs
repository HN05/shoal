//! What a stop saves of a workspace's agents and commands, and how
//! `shoal resume` resumes it or `shoal restore --discard-agent` discards it.
use super::creation::{WAITER, fail_setup, require_fix};
use super::*;
use shoal_core::execution::recovery::{SavedEntry, SavedKind, SavedValue};

/// The workspace's agent runs `agent.sh`, and its restore `resume.sh` with
/// the handoff prompt.
const AGENT: &str = "[agents.claude]\ncommand = ['sh', './agent.sh']\nresume_command = ['sh', './resume.sh', '{prompt}']\n";

/// A tracked command that runs until stopped.
const COMMAND: &str = "trap 'exit 0' TERM; touch command-started; while :; do sleep 1; done";

/// A workspace whose agent reports the session its `session` file names,
/// if any, as Claude Code's hooks do, then runs until stopped or until
/// `exit` exists, and whose restore writes its prompt to `restored`.
struct Stopped {
    name: &'static str,
    id: String,
    path: PathBuf,
}

impl Stopped {
    fn new(fixture: &Fixture, name: &'static str) -> Self {
        let workspace = fixture.add(name);
        let path = PathBuf::from(workspace["path"].as_str().unwrap());
        fs::write(
            path.join("agent.sh"),
            format!(
                "if [ -e session ]; then printf '{{\"session_id\":\"%s\"}}' \"$(cat session)\" | '{}' internal agent-state idle >/dev/null || exit 3; fi\n\
                 trap 'exit 0' TERM\ntouch started\nwhile [ ! -e exit ]; do sleep 1; done\n",
                support::shoal_binary()
            ),
        )
        .unwrap();
        fs::write(path.join("resume.sh"), "printf '%s' \"$1\" > restored\n").unwrap();
        let id = workspace["id"].as_str().unwrap().to_owned();
        Self { name, id, path }
    }

    /// Start the workspace's agent and wait until it runs.
    fn start_agent(&self, fixture: &Fixture) -> Child {
        let _ = fs::remove_file(self.path.join("started"));
        let agent = spawn(fixture.command().args([
            "start",
            "--in",
            &fixture.id(self.name),
            "--here",
            "--agent",
            "claude",
        ]));
        self.wait_running(fixture, "started");
        agent
    }

    /// Start [`COMMAND`] in the workspace and wait until it runs.
    fn start_command(&self, fixture: &Fixture) -> Child {
        let command = spawn(fixture.command().args([
            "run",
            "--workspace",
            &fixture.id(self.name),
            "--",
            "sh",
            "-c",
            COMMAND,
        ]));
        self.wait_running(fixture, "command-started");
        command
    }

    /// Wait until the child has written `marker`, so its TERM trap is set,
    /// and the daemon has recorded the process group of every execution. The
    /// marker alone can appear before the wrapper's start report is
    /// recorded, and a stop sent then reaches an execution whose launch is
    /// unproven.
    fn wait_running(&self, fixture: &Fixture, marker: &str) {
        wait_until(marker, || {
            self.path.join(marker).is_file()
                && self
                    .executions(fixture)
                    .iter()
                    .all(|execution| !execution["group_id"].is_null())
        });
    }

    fn executions(&self, fixture: &Fixture) -> Vec<Value> {
        let status = fixture.ok(&["status", &fixture.id(self.name)]);
        status["executions"].as_array().unwrap().clone()
    }

    /// The execution of the workspace's running agent.
    fn agent_execution(&self, fixture: &Fixture) -> String {
        let executions = self.executions(fixture);
        let agent = executions
            .iter()
            .find(|execution| execution["agent"] == "claude")
            .unwrap_or_else(|| panic!("no running agent: {executions:?}"));
        agent["id"].as_str().unwrap().to_owned()
    }

    /// Stop the workspace with `shoal stop`, wait for `children` to end,
    /// and return what the stop reported.
    fn stop(&self, fixture: &Fixture, children: Vec<Child>) -> Value {
        let stopped = fixture.ok(&["stop", &fixture.id(self.name)]);
        for child in children {
            child.wait_with_output().unwrap();
        }
        stopped
    }

    /// Save the record of the agent of `execution`, stopped for `reason`,
    /// as the daemon saves it for the stop's wrapper. It replaces the last
    /// session `shoal stop` left, as a stop for another reason saves it.
    fn save_record(&self, fixture: &Fixture, execution: &str, reason: &str) {
        let record = serde_json::json!({
            "agent": "claude", "stop_reason": reason, "stage": "stopped", "mode": "worker",
        });
        fixture.save_agent(&self.id, execution, &record.to_string());
    }

    /// Whether the agent of `execution` waits for `shoal resume`.
    fn has_record(&self, fixture: &Fixture, execution: &str) -> bool {
        (self.saved(fixture, SavedKind::Stopped).iter())
            .any(|entry| entry.execution.as_str() == execution)
    }

    /// What the workspace saved of `kind`.
    fn saved(&self, fixture: &Fixture, kind: SavedKind) -> Vec<SavedEntry> {
        let mut saved = fixture.saved(&self.id);
        saved.retain(|entry| entry.kind() == kind);
        saved
    }

    /// Whether stopped agents or commands wait for `shoal resume`.
    fn pending(&self, fixture: &Fixture) -> bool {
        (fixture.saved(&self.id).iter()).any(|entry| entry.kind() != SavedKind::LastSession)
    }

    /// The agents' last sessions, as `(agent, session, moved)`.
    fn last_sessions(&self, fixture: &Fixture) -> Vec<(String, Option<String>, bool)> {
        (self.saved(fixture, SavedKind::LastSession).into_iter())
            .filter_map(|entry| match entry.value {
                SavedValue::LastSession(last) => Some((
                    last.agent.to_string(),
                    last.session.map(|session| session.to_string()),
                    last.moved,
                )),
                _ => None,
            })
            .collect()
    }

    /// Run `shoal resume` for the workspace in this process, with `args`.
    fn resume(&self, fixture: &Fixture, args: &[&str]) -> Output {
        fixture
            .command()
            .args(["resume", &fixture.id(self.name)])
            .args(args)
            .output()
            .unwrap()
    }

    /// Run `shoal restore --discard-agent` for the workspace in this process.
    fn discard(&self, fixture: &Fixture) -> Output {
        let workspace = fixture.id(self.name);
        (fixture.command())
            .args(["restore", &workspace, "--discard-agent"])
            .output()
            .unwrap()
    }

    /// The prompt the restore received.
    fn handoff(&self) -> String {
        fs::read_to_string(self.path.join("restored")).unwrap()
    }
}

fn spawn(command: &mut Command) -> Child {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// The handoff names the stopped [`COMMAND`] in a list of its own.
fn names_the_command(handoff: &str) -> bool {
    handoff.contains("\n- sh -c 'trap")
}

#[test]
fn stop_saves_agents_and_commands_preserving_work_and_leases() {
    let fixture = Fixture::with_config(Some(AGENT));
    let workspace = Stopped::new(&fixture, "stopped");
    fixture.ok(&["acquire", "port", "web", "--space", &fixture.id("stopped")]);
    fs::write(workspace.path.join("unfinished"), "work in progress").unwrap();
    let before = fixture.ok(&["status", &fixture.id("stopped")]);
    let agent = workspace.start_agent(&fixture);
    let command = workspace.start_command(&fixture);
    let stopped = workspace.stop(&fixture, vec![agent, command]);
    assert_eq!(stopped["saved"], true, "{stopped}");

    let after = fixture.ok(&["status", &fixture.id("stopped")]);
    assert_eq!(after["workspace"]["state"], before["workspace"]["state"]);
    assert_eq!(after["ports"].as_array().unwrap().len(), 1, "{after}");
    assert!(
        after["executions"].as_array().unwrap().is_empty(),
        "{after}"
    );
    assert_eq!(
        fs::read_to_string(workspace.path.join("unfinished")).unwrap(),
        "work in progress"
    );
    let commands = workspace.saved(&fixture, SavedKind::Command);
    let [command] = commands.as_slice() else {
        panic!("{commands:?}");
    };
    let SavedValue::Command(argv) = &command.value else {
        panic!("{command:?}");
    };
    assert_eq!(argv[0], "sh", "{command:?}");
    assert!(workspace.pending(&fixture));

    let output = workspace.resume(&fixture, &["--focus"]);
    assert!(output.status.success(), "{}", printed(&output));
    let handoff = workspace.handoff();
    assert!(names_the_command(&handoff), "{handoff}");
    assert!(!workspace.pending(&fixture));
}

#[test]
fn a_restored_stopped_agent_is_told_the_commands_stopped_with_it() {
    let fixture = Fixture::with_config(Some(AGENT));
    let workspace = Stopped::new(&fixture, "stopped");
    let agent = workspace.start_agent(&fixture);
    let command = workspace.start_command(&fixture);
    let execution = workspace.agent_execution(&fixture);
    workspace.stop(&fixture, vec![agent, command]);
    // A stop other than `shoal stop`, such as a daemon shutdown's, keeps the
    // agent as stopped work.
    workspace.save_record(&fixture, &execution, "the Shoal daemon is stopping");
    assert_eq!(
        (
            workspace.saved(&fixture, SavedKind::Stopped).len(),
            workspace.saved(&fixture, SavedKind::Command).len()
        ),
        (1, 1)
    );

    let output = workspace.resume(&fixture, &["--focus"]);
    assert!(output.status.success(), "{}", printed(&output));
    let handoff = workspace.handoff();
    assert!(names_the_command(&handoff), "{handoff}");
    assert!(!workspace.pending(&fixture));
}

#[test]
fn resume_without_an_agent_reports_stopped_commands_once() {
    let fixture = Fixture::with_config(Some(AGENT));
    let workspace = Stopped::new(&fixture, "stopped");
    let command = workspace.start_command(&fixture);
    workspace.stop(&fixture, vec![command]);
    assert!(workspace.pending(&fixture));

    let output = workspace.resume(&fixture, &["--focus"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert!(!workspace.pending(&fixture));
    assert!(!workspace.resume(&fixture, &["--focus"]).status.success());
}

/// Each space's daemon decides its own resume: a workspace whose setup
/// failed is refused, naming `shoal setup`, while the others resume.
#[test]
fn resume_refuses_a_failed_setup_and_resumes_the_others() {
    let fixture = Fixture::with_config(Some(&format!("{WAITER}{AGENT}")));
    let workspace = Stopped::new(&fixture, "stopped");
    let command = workspace.start_command(&fixture);
    workspace.stop(&fixture, vec![command]);
    require_fix(&fixture);
    fail_setup(&fixture, "failing");

    let resume = [
        "--json",
        "resume",
        &fixture.id("stopped"),
        &fixture.id("failing"),
    ];
    let refused = fixture.run(&resume);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let report: Value = serde_json::from_slice(&refused.stdout).unwrap();
    let failed: Vec<_> = (report["failed"].as_array().unwrap().iter())
        .map(|failure| failure["workspace"].as_str().unwrap())
        .collect();
    assert_eq!(failed, ["failing"], "{}", printed(&refused));
    assert!(
        failed_error(&report).contains("shoal setup"),
        "{}",
        printed(&refused)
    );
    // The other space's stopped command is reported, as its resume does.
    assert_eq!(report["commands"][0]["workspace"], "stopped", "{report}");
}

/// The error of the one failure `report` lists.
fn failed_error(report: &Value) -> &str {
    report["failed"][0]["error"].as_str().unwrap()
}

#[test]
fn resume_continues_an_agent_that_exited_on_its_own() {
    let fixture = Fixture::with_config(Some(&format!("{AGENT}[cleanup.done]\nenabled = false\n")));
    let workspace = Stopped::new(&fixture, "stopped");
    // An agent `shoal stop` stops leaves its session as one that exits on its
    // own does.
    fs::write(workspace.path.join("session"), "stopped-session").unwrap();
    let agent = workspace.start_agent(&fixture);
    workspace.stop(&fixture, vec![agent]);
    assert_eq!(
        workspace.last_sessions(&fixture),
        [("claude".into(), Some("stopped-session".into()), false)]
    );
    assert!(!workspace.pending(&fixture));

    // A new agent replaces it, and leaves its own session when it exits on
    // its own.
    fs::write(workspace.path.join("session"), "quit-session").unwrap();
    let agent = workspace.start_agent(&fixture);
    fs::write(workspace.path.join("exit"), "").unwrap();
    let output = agent.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", printed(&output));
    assert_eq!(
        workspace.last_sessions(&fixture),
        [("claude".into(), Some("quit-session".into()), false)]
    );
    assert!(!workspace.pending(&fixture));

    let output = workspace.resume(&fixture, &["--focus"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert!(workspace.path.join("restored").exists());
    // The restored agent exited on its own too; finishing the assignment
    // forgets it.
    assert!(!workspace.last_sessions(&fixture).is_empty());
    fixture.ok(&["done", &fixture.id("stopped")]);
    assert_eq!(workspace.last_sessions(&fixture), []);
    assert!(workspace.path.is_dir());
    assert!(!workspace.resume(&fixture, &["--focus"]).status.success());
}

#[test]
fn discarding_clears_pending_recovery_without_launching_an_agent() {
    let fixture = Fixture::with_config(Some(AGENT));
    let workspace = Stopped::new(&fixture, "stopped");
    let agent = workspace.start_agent(&fixture);
    let execution = workspace.agent_execution(&fixture);
    // Protection keeps the record of an agent it stopped while the wrapper
    // still runs; discarding leaves an agent whose execution is active.
    workspace.save_record(&fixture, &execution, "test memory pressure");
    assert!(!workspace.discard(&fixture).status.success());
    assert!(workspace.has_record(&fixture, &execution));
    fixture.forget_saved(&execution);
    workspace.stop(&fixture, vec![agent]);
    workspace.save_record(&fixture, &execution, "test memory pressure");
    // Discarding does not depend on valid current restore configuration.
    fs::write(
        workspace.path.join(".shoal.toml"),
        "[agents.claude]\nresume_command = ['./missing', '{diff_base}']\n",
    )
    .unwrap();

    let output = fixture.run(&["restore", &fixture.id("stopped"), "--discard-agent"]);
    assert!(output.status.success(), "{}", printed(&output));
    assert!(!workspace.pending(&fixture));
    assert!(!workspace.path.join("restored").exists());
    assert!(workspace.path.is_dir());
}

#[test]
fn manual_resume_consumes_the_record_on_start_even_if_other_commands_run_or_restore_fails() {
    let fixture = Fixture::with_config(Some(AGENT));
    let workspace = Stopped::new(&fixture, "stopped");
    let agent = workspace.start_agent(&fixture);
    let execution = workspace.agent_execution(&fixture);
    workspace.stop(&fixture, vec![agent]);
    workspace.save_record(&fixture, &execution, "test memory pressure");
    fs::write(
        workspace.path.join("resume.sh"),
        "printf changed > restored\nexit 7\n",
    )
    .unwrap();
    let unrelated = workspace.start_command(&fixture);

    let output = workspace.resume(&fixture, &["--focus"]);
    assert_eq!(output.status.code(), Some(7), "{}", printed(&output));
    assert_eq!(workspace.handoff(), "changed");
    assert!(!workspace.has_record(&fixture, &execution));
    workspace.stop(&fixture, vec![unrelated]);
}

/// A failed launch named beside a space with stopped work restores with
/// it, rather than being passed over for that space's own restore.
#[test]
fn a_failed_launch_restores_beside_a_stopped_space() {
    let fixture = Fixture::with_config(Some(AGENT));
    let workspace = Stopped::new(&fixture, "stopped");
    let command = workspace.start_command(&fixture);
    workspace.stop(&fixture, vec![command]);
    // A launch its caller runs itself, which fails before its agent starts.
    let failed = fixture.add("failed");
    let failed = failed["id"].as_str().unwrap();
    let launch = serde_json::json!({"agent": "claude", "here": true});
    let queued = fixture
        .request(serde_json::json!({"queue_agent": {"workspace": failed, "launch": launch}}));
    let entry = queued["data"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{queued}"));
    let ended =
        fixture.request(serde_json::json!({"queue_fail": {"entry": entry, "error": "no place"}}));
    assert!(ended.get("error").is_none(), "{ended}");

    let restored = fixture.ok(&["resume", &fixture.id("stopped"), failed]);

    let queued: Vec<_> = (restored["queued"].as_array().unwrap().iter())
        .filter_map(|entry| entry["space_id"].as_str())
        .collect();
    assert!(queued.contains(&failed), "{restored}");
}
