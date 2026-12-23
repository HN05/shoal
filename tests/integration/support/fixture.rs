use rustix::process::{Pid, Signal, WaitOptions, kill_process_group, waitpid};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

use crate::support::{
    self,
    daemon::{CommandGroup, DaemonGuard},
    git,
    home::Home,
    repository_with,
};

/// Isolates a test daemon from the host's load, and keeps it from holding
/// the host awake.
pub const HOST_INDEPENDENT: &str = "machine.overload.warning.enabled = false\n\
    machine.overload.memory.enabled = false\n\
    machine.overload.disk.enabled = false\n\
    machine.keep_awake = \"off\"\n";

const CHAT_AGENT: &str = "#!/bin/sh\ntrap 'exit 0' TERM\n\
    printf %s \"$SHOAL_SCOPE_TOKEN\" > \"$HOME/scope-$SHOAL_SPACE.tmp\"\n\
    mv \"$HOME/scope-$SHOAL_SPACE.tmp\" \"$HOME/scope-$SHOAL_SPACE\"\n\
    while kill -0 \"$PPID\" 2>/dev/null && [ ! -e \"$HOME/exit-$SHOAL_SPACE\" ]; do sleep 1; done\n";

pub struct Base {
    // Fields drop in declaration order: the commands stop while the daemon
    // still answers them, and the home stops what left their group.
    sessions: Sessions,
    pub commands: CommandGroup,
    pub daemon: DaemonGuard,
    pub root: Home,
    pub repo: PathBuf,
}

pub fn home() -> Home {
    let root = Home::new();
    support::forge::install(root.path());
    root
}

pub struct Snapshot {
    database: rusqlite::Connection,
    _directory: tempfile::TempDir,
}

impl std::ops::Deref for Snapshot {
    type Target = rusqlite::Connection;

    fn deref(&self) -> &Self::Target {
        &self.database
    }
}

/// The details `shoal view` prints of each entity, in its order.
pub fn details(views: &Value) -> Value {
    let views = views["views"].as_array().expect("the views");
    (views.iter())
        .map(|view| the_only(&view["details"]).clone())
        .collect()
}

/// The content of the one section `shoal view` prints.
pub fn shown_section(views: &Value) -> Value {
    the_only(&views["views"][0]["sections"][0]["shown"]).clone()
}

/// What the one variant of `tagged` holds.
fn the_only(tagged: &Value) -> &Value {
    let mut variants = tagged.as_object().into_iter().flatten();
    match (variants.next(), variants.next()) {
        (Some((_, shown)), None) => shown,
        _ => panic!("one kind of content: {tagged}"),
    }
}

impl Base {
    pub fn start(root: Home, config: &str, name: &str, files: &[(&str, &str)]) -> Self {
        Self::start_with_env(root, (config, &[]), name, files)
    }

    pub fn start_with_env(
        root: Home,
        (config, env): (&str, &[(&str, &str)]),
        name: &str,
        files: &[(&str, &str)],
    ) -> Self {
        write_global_config(root.path(), &format!("{config}{STUB_AGENT}"));
        let repo = offline_repository(root.path(), name, files);
        let mut command = support::cli(root.path());
        command.envs(env.iter().copied());
        let daemon = DaemonGuard::start(root.path(), &mut command);
        let base = Self {
            sessions: Sessions::default(),
            commands: CommandGroup::new(),
            daemon,
            root,
            repo,
        };
        base.ok(&["repo", "add", base.repo.to_str().unwrap()]);
        base
    }

    pub fn restart(&mut self) {
        self.restart_with_env(&[]);
    }

    /// The space `shoal start` starts with `args` and the stub agent, once
    /// its workspace is ready and the stub agent has ended. On a joined
    /// machine the start stays on this machine, so the space is here.
    pub fn started(&self, args: &[&str]) -> Value {
        let machine = self.own_machine().filter(|_| !args.contains(&"--machine"));
        let here = machine.as_deref().map(|machine| ["--machine", machine]);
        let args = [args, here.as_ref().map_or(&[][..], |here| &here[..])].concat();
        let output = self.run(&[&["--json"][..], &stub_start(&args)].concat());
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let started = first_json(&output.stdout);
        let id = started["id"].as_str().unwrap().to_owned();
        let space = support::wait::wait_for("the started space's agent to end", || {
            let space = self.space(&id);
            let settled = space["state"] == "ready" || space["state"] == "failed";
            (settled && agent_ended(&space)).then_some(space)
        });
        // The stub's exit alerts its coordinator, which tests do not expect.
        self.ok(&["alert", "clear"]);
        space
    }

    /// Takes the assignment Shoal tells the agent of the space `space`, by
    /// ID, when an item is linked to it as assigned, so that the next wait
    /// shows only forge activity.
    pub fn take_assignment(&self, space: &str) {
        support::wait::wait_for("the assignment Shoal tells the agent", || {
            let taken = self.ok(&["watch", "--space", space, "--timeout", "1"]);
            let updates = taken["updates"].as_array().unwrap();
            assert!(updates.iter().all(is_assignment), "{taken}");
            (!updates.is_empty()).then_some(())
        });
    }

    /// This machine's ID in the network it joined or hosts.
    fn own_machine(&self) -> Option<String> {
        let hub = self.ok(&["status"])["daemon"]["hub"].clone();
        let id = match hub["role"].as_str()? {
            "member" => hub["membership"]["member"].clone(),
            _ => {
                let members = self.ok(&["network", "ls"])["members"].clone();
                let own = (members.as_array()?.iter()).find(|member| member["hub"] == true)?;
                own["id"].clone()
            }
        };
        id.as_str().map(str::to_owned)
    }

    /// A running daemon would not read a change to its store until it
    /// restarts, and could overwrite it with a snapshot.
    pub fn restart_after(&mut self, change: impl FnOnce()) {
        self.daemon.kill();
        change();
        let mut command = support::cli(self.root.path());
        self.daemon = DaemonGuard::start(self.root.path(), &mut command);
    }

    pub fn restart_with_env(&mut self, env: &[(&str, &str)]) {
        let mut command = support::cli(self.root.path());
        command.envs(env.iter().copied());
        self.daemon.restart(self.root.path(), &mut command);
    }

    pub fn command(&self) -> Command {
        let mut command = support::cli(self.root.path());
        self.commands.join(&mut command);
        command
    }

    /// The hang guard outlasts the daemon's own on the tools it runs.
    pub fn output(&self, command: &mut Command) -> Output {
        match support::run::try_output_within(command, Duration::from_secs(300)) {
            Ok(output) => output,
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {
                panic!("{error}\n{}", self.hang_report())
            }
            Err(error) => panic!("{error}"),
        }
    }

    pub fn hang_report(&self) -> String {
        support::hang_report::hang_report(self.root.path(), self.daemon.child.id())
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.output(self.command().args(args))
    }

    pub fn ok(&self, args: &[&str]) -> Value {
        self.ok_from(&mut self.command(), args)
    }

    pub fn ok_from(&self, command: &mut Command, args: &[&str]) -> Value {
        let output = self.output(command.arg("--json").args(args));
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    /// The space `shoal start` starts with `args` and the stub agent from
    /// `command`, once its workspace is set up.
    pub fn started_from(&self, command: &mut Command, args: &[&str]) -> Value {
        let output = self.output(command.arg("--json").args(stub_start(args)));
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        first_json(&output.stdout)
    }

    pub fn request(&self, method: Value) -> Value {
        self.request_as(method, None)
    }

    pub fn chats(&self) -> Value {
        let spaces = self.request(json!({"list_spaces": {"question": "control"}}));
        (spaces["data"].as_array().unwrap().iter())
            .filter(|space| space.get("path").is_none())
            .cloned()
            .collect()
    }

    pub fn request_as(&self, method: Value, scope: Option<&str>) -> Value {
        let root = self.root.path();
        let protocol = support::daemon_client::protocol(root);
        support::daemon_client::exchange(
            root,
            &json!({"protocol": protocol, "id": 1, "method": method, "scope": scope}),
        )
    }

    pub fn run_chat(&self, name: &str, args: &[&str]) -> (std::process::Child, String) {
        self.run_chat_with(name, args, |_| {})
    }

    pub fn run_chat_with(
        &self,
        name: &str,
        args: &[&str],
        prepare: impl FnOnce(&mut Command),
    ) -> (std::process::Child, String) {
        self.run_chat_mode("chat", name, args, prepare)
    }

    pub fn run_chat_mode(
        &self,
        mode: &str,
        name: &str,
        args: &[&str],
        prepare: impl FnOnce(&mut Command),
    ) -> (std::process::Child, String) {
        // Agents already running keep the script they started with.
        support::install_test_script(self.root.path().join("bin/claude"), CHAT_AGENT);
        // A launch from a terminal runs in a session of the default host,
        // zmx, which must give the chat a terminal; a test's own zmx stays.
        let zmx = self.root.path().join("bin/zmx");
        if !zmx.exists() {
            support::install_test_script(zmx, support::zmx::terminal_zmx());
        }
        // Its own session, whose controlling terminal it hands its agent.
        let mut command = support::cli(self.root.path());
        // SAFETY: the hook makes only system calls, which are
        // async-signal-safe, and allocates nothing.
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(
                &mut command,
                support::control_terminal_on_stdin,
            );
        }
        command.current_dir(&self.repo).args([
            "start", "--mode", mode, "--here", "--agent", "claude", "--name", name,
        ]);
        prepare(&mut command);
        let (master, slave) = support::pty::open();
        let mut child = command
            .args(args)
            .stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(slave)
            .spawn()
            .unwrap();
        let leader = Pid::from_child(&child);
        self.sessions.0.lock().unwrap().push(leader);
        let transcript = drain(master);
        match support::wait::try_wait_for(|| self.tracked_chat(name)) {
            Some(id) => (child, id),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                let shown = String::from_utf8_lossy(&transcript.lock().unwrap()).into_owned();
                panic!("the chat's agent was never tracked: {shown}");
            }
        }
    }

    pub fn chat_scope(&self, id: &str) -> String {
        let path = self.root.path().join(format!("scope-{id}"));
        support::wait::wait_until("the chat's agent started", || path.exists());
        fs::read_to_string(path).unwrap()
    }

    pub fn end_chat_agent(&self, id: &str) {
        fs::write(self.root.path().join(format!("exit-{id}")), "").unwrap();
        support::wait::wait_until("the chat's agent exited", || {
            let chats = self.chats();
            (chats.as_array().unwrap().iter())
                .any(|chat| chat["id"] == id && !crate::support::runs(chat))
        });
    }

    fn tracked_chat(&self, name: &str) -> Option<String> {
        let chats = self.chats();
        let chat = (chats.as_array()?.iter()).find(|chat| chat["name"] == name)?;
        let id = chat["id"].as_str()?.to_owned();
        let agents = self.request(json!("list_agents"));
        let tracked = (agents["data"].as_array()?.iter()).any(|agent| agent["space_id"] == id);
        tracked.then_some(id)
    }

    pub fn id(&self, name: &str) -> String {
        support::daemon_client::space_id(self.root.path(), name)
    }

    /// The record `shoal list` gives the space `space` names, by its ID or
    /// its name: this machine's own record, else what another machine
    /// reported, without whether the caller controls it.
    pub fn space(&self, space: &str) -> Value {
        let id = self.id(space);
        let listed = self.ok(&["list", "--hidden"]);
        let records: Vec<&Value> = (listed.as_array().into_iter().flatten())
            .filter(|record| record["id"] == id.as_str())
            .collect();
        let found = (records.iter())
            .find(|record| record.get("machine").is_none())
            .or(records.first());
        let mut record = (found.map(|record| (*record).clone()))
            .unwrap_or_else(|| panic!("shoal list has no space {space}: {listed}"));
        if let Some(fields) = record.as_object_mut() {
            fields.remove("controls");
        }
        record
    }

    /// The overview `shoal view` shows of the space `space` names, by its
    /// ID or its name.
    pub fn overview(&self, space: &str) -> Value {
        let number = &self.space(space)["number"];
        details(&self.ok(&["view", &format!("s{number}")]))[0].clone()
    }

    /// The section `section` of the space `space` names, by its ID or its
    /// name, as `shoal view` shows it.
    pub fn section(&self, space: &str, section: &str) -> Value {
        let number = &self.space(space)["number"];
        shown_section(&self.ok(&["view", &format!("s{number}/{section}")]))
    }

    /// The section as [`Self::section`] reads it, or none while this
    /// machine does not run the space, which keeps its sections.
    pub fn section_here(&self, space: &str, section: &str) -> Option<Value> {
        let number = self.space(space)["number"].clone();
        let output = self.run(&["--json", "view", &format!("s{number}/{section}")]);
        output
            .status
            .success()
            .then(|| shown_section(&serde_json::from_slice(&output.stdout).unwrap()))
    }

    pub fn database(&self) -> Snapshot {
        let directory = tempfile::tempdir_in(self.root.path()).unwrap();
        let path = directory.path().join("copy.db");
        self.copy_store(&path);
        Snapshot {
            database: shoal_store::test_support::open_database(path).unwrap(),
            _directory: directory,
        }
    }

    pub fn copy_store(&self, destination: &Path) {
        let response = self.request(json!({"copy_store": {"destination": destination}}));
        assert!(destination.is_file(), "{response}");
    }

    pub fn edit_database(&mut self, change: impl FnOnce(rusqlite::Connection)) {
        let path = self.root.path().join("state/state.db");
        self.restart_after(|| change(shoal_store::test_support::open_database(path).unwrap()));
    }

    /// Saves `json` as the agent of the space `id`, in place of the stub
    /// agent it started with, since a space has one agent.
    pub fn save_agent(&mut self, id: &str, execution: &str, json: &str) {
        let (space, execution) = (id.into(), execution.into());
        self.edit_database(|mut db| {
            forget_stub(&mut db, id);
            shoal_agents::saved_agents::seeds::saved_json_into(&mut db, &space, &execution, json)
                .unwrap();
        });
    }

    /// Put the workspace `id` in `state`, as an operation the daemon was
    /// making when it stopped leaves it.
    pub fn put_workspace(&mut self, id: &str, state: shoal_protocol::state::WorkspaceState) {
        self.edit_database(|mut db| {
            shoal_store::test_support::lifecycles::put_workspace_in(&mut db, id, state).unwrap();
        });
    }

    /// Saves `json` as the last session of the space `id`'s agent, in
    /// place of the stub agent it started with.
    pub fn save_last_session(&mut self, id: &str, json: &str) {
        self.edit_database(|mut db| {
            forget_stub(&mut db, id);
            let save = shoal_agents::saved_agents::seeds::last_session_into;
            save(&mut db, &id.into(), json).unwrap();
        });
    }

    pub fn forget_saved(&mut self, execution: &str) {
        self.edit_database(|mut db| {
            shoal_agents::saved_agents::seeds::forget_in(&mut db, &execution.into()).unwrap();
        });
    }

    /// Record `execution` in place of its earlier record, as the daemon
    /// does.
    pub fn record_execution(&mut self, execution: &shoal_protocol::model::Execution) {
        self.edit_database(|mut db| {
            let seed = |tx: &shoal_store::Write<'_>| {
                shoal_store::test_support::seeds::execution(tx, execution)
            };
            shoal_store::test_support::seeded(&mut db, seed).unwrap();
        });
    }

    /// Forget the execution `id`, as its end does.
    pub fn forget_execution(&mut self, id: &str) {
        self.edit_database(|mut db| {
            let seed = |tx: &shoal_store::Write<'_>| {
                shoal_store::test_support::seeds::ended_execution(tx, &id.into())
            };
            shoal_store::test_support::seeded(&mut db, seed).unwrap();
        });
    }

    /// The execution `id` the daemon's store records.
    pub fn recorded_execution(&self, id: &str) -> Option<shoal_protocol::model::Execution> {
        let db = self.database();
        let read = shoal_store::test_support::read_with(&db, &[]).unwrap();
        shoal_store::find_execution(read.state(), &id.into()).unwrap()
    }

    pub fn saved_record(
        &self,
        id: &str,
        execution: &str,
    ) -> Option<shoal_core::execution::recovery::Record> {
        use shoal_core::execution::recovery::SavedValue;
        (self.saved(id).into_iter())
            .find(|entry| entry.execution.as_str() == execution)
            .and_then(|entry| match entry.value {
                SavedValue::Stopped(record) => Some(*record),
                _ => None,
            })
    }

    pub fn saved(&self, id: &str) -> Vec<shoal_core::execution::recovery::SavedEntry> {
        shoal_agents::saved_agents::seeds::saved_in(&self.database(), &id.into()).unwrap()
    }
}

/// The commands [`Base::run_chat`] starts leave the fixture's group.
#[derive(Default)]
struct Sessions(std::sync::Mutex<Vec<Pid>>);

impl Drop for Sessions {
    fn drop(&mut self) {
        for leader in self.0.lock().unwrap().drain(..) {
            // A leader the test reaped may have given its ID to another
            // process, so only an unreaped one names its session still.
            if waitpid(Some(leader), WaitOptions::NOHANG).is_err() {
                continue;
            }
            let _ = kill_process_group(leader, Signal::KILL);
        }
    }
}

/// A process never blocks on a full terminal.
fn drain(mut master: fs::File) -> std::sync::Arc<std::sync::Mutex<Vec<u8>>> {
    use std::io::Read;
    let transcript = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = transcript.clone();
    std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        loop {
            match master.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => kept.lock().unwrap().extend_from_slice(&buffer[..read]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => break,
            }
        }
    });
    transcript
}

fn write_global_config(root: &Path, config: &str) {
    fs::create_dir_all(root.join(".config/shoal")).unwrap();
    fs::write(
        root.join(".config/shoal/config.toml"),
        format!("{HOST_INDEPENDENT}{config}"),
    )
    .unwrap();
}

fn offline_repository(root: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let repo = repository_with(root, name, files);
    git(&repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    // Fetches over SSH, as the daemon's background sync of a GitHub
    // origin a test adds, fail here without reaching the network; a test
    // that serves SSH itself sets its own command.
    support::set_config(&repo, &[("core.sshCommand", "false")]);
    repo
}

/// The first of the JSON documents a command printed, such as the space a
/// start prints before its agent's queue entry.
pub fn first_json(stdout: &[u8]) -> Value {
    let mut documents = serde_json::Deserializer::from_slice(stdout).into_iter::<Value>();
    documents.next().expect("the command prints JSON").unwrap()
}

/// Whether the agent of `space`, as `shoal status` shows the space, has
/// ended.
pub fn agent_ended(space: &Value) -> bool {
    let agent = space["space_state"]["agent"]["state"].as_str();
    matches!(agent, Some("stopped" | "asleep" | "failed"))
}

/// Whether `update` is the assignment Shoal tells a space's agent when an
/// item is linked to it as assigned.
pub fn is_assignment(update: &Value) -> bool {
    let message = update["message"].as_str().unwrap_or_default();
    update["kind"] == "assigned" || message.starts_with("Shoal assigned")
}

/// Forgets what the stub agent the space `space` started with saved.
fn forget_stub(db: &mut rusqlite::Connection, space: &str) {
    use shoal_agents::saved_agents::seeds;
    let saved = seeds::saved_in(db, &space.into()).unwrap().into_iter();
    let stub = |saved: &shoal_core::execution::recovery::SavedEntry| {
        saved.agent().is_some_and(|agent| agent.name() == "stub")
    };
    for stub in saved.filter(stub) {
        seeds::forget_in(db, &stub.execution).unwrap();
    }
}

/// The agent of the spaces tests start, which ends at once, so a space has
/// an agent without running one. As a table of its own, it follows whatever
/// table a test's config ends with.
pub const STUB_AGENT: &str =
    "\n[agents.profiles.stub]\ncommand = ['true']\nresume_command = ['true']\n";

/// `shoal start` with `args` and the stub agent, returning once the
/// workspace is set up.
pub fn stub_start<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let stub = ["--wait", "--here", "--agent", "stub", "--prompt", "wait"];
    [&["start"][..], args, &stub].concat()
}
