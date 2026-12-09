//! The base each test binary's `Fixture` wraps: an isolated home whose forge
//! requests reach only the scripted forge, a registered repository and a
//! daemon, with the commands tests run against them.
use rustix::process::{Pid, Signal, WaitOptions, kill_process_group, waitpid};
use serde_json::{Value, json};
use std::{
    fs,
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

/// Global config that keeps the runner's load out of a test daemon's
/// decisions. Overload warnings would add a message to each running agent's
/// workspace whenever the runner is short of disk space, memory or CPU.
/// Memory readings would hold a heavy agent's start, such as `start --here`'s,
/// which then exits without running it, while the runner's memory reads
/// unhealthy, and stop a running agent once it reads critical. The daemon's
/// unit tests cover both.
pub const NO_HOST_LOAD: &str =
    "machine.overload.warning.enabled = false\nmachine.overload.memory.enabled = false\n";

/// A chat's agent for [`Base::run_chat`]: it keeps the scope token it
/// carries for [`Base::chat_scope`], written whole under a temporary name
/// and renamed so that the file never exists partly written, then runs until
/// its wrapper stops it or exits, or [`Base::end_chat_agent`] ends it.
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

/// A new home under `/tmp` with the scripted forge installed, to prepare
/// before [`Base::start`] takes it.
pub fn home() -> Home {
    let root = Home::new();
    support::forge::install(root.path());
    root
}

impl Base {
    /// Start a daemon in `root` with `config` after [`NO_HOST_LOAD`]
    /// as the global config, and register repository `name` holding `files`,
    /// whose `main` is on its origin.
    pub fn start(root: Home, config: &str, name: &str, files: &[(&str, &str)]) -> Self {
        Self::start_with_env(root, (config, &[]), name, files)
    }

    /// [`Self::start`], with the daemon running with `env` added.
    pub fn start_with_env(
        root: Home,
        (config, env): (&str, &[(&str, &str)]),
        name: &str,
        files: &[(&str, &str)],
    ) -> Self {
        write_global_config(root.path(), config);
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

    /// [`Self::restart`], making `change` while the daemon is stopped, such
    /// as to the records its store keeps, which a running daemon would not
    /// read until it restarts and could overwrite with a snapshot.
    pub fn restart_after(&mut self, change: impl FnOnce()) {
        self.daemon.kill();
        change();
        let mut command = support::cli(self.root.path());
        self.daemon = DaemonGuard::start(self.root.path(), &mut command);
    }

    /// [`Self::restart`], with the daemon running with `env` added.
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

    /// What the Shoal command `command` printed once it ended. One still
    /// running after five minutes fails the test, naming it: a hang guard
    /// that outlasts the daemon's own on the tools it runs.
    pub fn output(&self, command: &mut Command) -> Output {
        support::run::output_within(command, Duration::from_secs(300))
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.output(self.command().args(args))
    }

    pub fn ok(&self, args: &[&str]) -> Value {
        self.ok_from(&mut self.command(), args)
    }

    /// The JSON `command` prints with `args`, which must succeed.
    pub fn ok_from(&self, command: &mut Command, args: &[&str]) -> Value {
        let output = self.output(command.arg("--json").args(args));
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    pub fn request(&self, method: Value) -> Value {
        self.request_as(method, None)
    }

    /// The chats the daemon records, running or stopped, as an array.
    pub fn chats(&self) -> Value {
        let spaces = self.request(json!({"list_spaces": {"question": "control"}}));
        (spaces["data"].as_array().unwrap().iter())
            .filter(|space| space.get("path").is_none())
            .cloned()
            .collect()
    }

    /// The daemon's answer to `method` from a caller with `scope`, or the user.
    pub fn request_as(&self, method: Value, scope: Option<&str>) -> Value {
        let root = self.root.path();
        let protocol = support::daemon_client::protocol(root);
        support::daemon_client::exchange(
            root,
            &json!({"protocol": protocol, "id": 1, "method": method, "scope": scope}),
        )
    }

    /// Start the chat `name` with `shoal start --mode chat --here` in the
    /// registered checkout, on a terminal of its own, with `args` such as
    /// `--parent`, its agent a fake `claude` that runs until its wrapper
    /// stops or leaves it, in a session of a fake `zmx` unless the test
    /// installed its own, and return the `shoal start` process and the
    /// chat's ID once the daemon tracks its agent.
    pub fn run_chat(&self, name: &str, args: &[&str]) -> (std::process::Child, String) {
        self.run_chat_with(name, args, |_| {})
    }

    /// [`Self::run_chat`] with the command `prepare` adjusts, such as with
    /// the terminal host's variables or another checkout to start in.
    pub fn run_chat_with(
        &self,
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
            "start", "--mode", "chat", "--here", "--agent", "claude", "--name", name,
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

    /// The scope token the agent [`Self::run_chat`] runs in the chat `id`
    /// carries, which its hooks report with, once it wrote it whole.
    pub fn chat_scope(&self, id: &str) -> String {
        let path = self.root.path().join(format!("scope-{id}"));
        support::wait::wait_until("the chat's agent started", || path.exists());
        fs::read_to_string(path).unwrap()
    }

    /// End the agent [`Self::run_chat`] runs in the chat `id` as if it exited
    /// on its own, and wait until its chat no longer runs.
    pub fn end_chat_agent(&self, id: &str) {
        fs::write(self.root.path().join(format!("exit-{id}")), "").unwrap();
        support::wait::wait_until("the chat's agent exited", || {
            let chats = self.chats();
            (chats.as_array().unwrap().iter())
                .any(|chat| chat["id"] == id && !crate::support::runs(chat))
        });
    }

    /// The ID of the chat `name`, once the daemon tracks its agent.
    fn tracked_chat(&self, name: &str) -> Option<String> {
        let chats = self.chats();
        let chat = (chats.as_array()?.iter()).find(|chat| chat["name"] == name)?;
        let id = chat["id"].as_str()?.to_owned();
        let agents = self.request(json!("list_agents"));
        let tracked = (agents["data"].as_array()?.iter()).any(|agent| agent["space_id"] == id);
        tracked.then_some(id)
    }

    /// The ID of the space named `name`, which commands select it by,
    /// since a name never does.
    pub fn id(&self, name: &str) -> String {
        support::daemon_client::space_id(self.root.path(), name)
    }

    /// The daemon's store, opened beside it.
    pub fn database(&self) -> rusqlite::Connection {
        shoal_store::test_support::open_database(self.root.path().join("state/state.db")).unwrap()
    }

    /// Save the recovery record `json` as what `execution` saved in the
    /// space `id`, as a stop does.
    pub fn save_agent(&self, id: &str, execution: &str, json: &str) {
        let (space, execution) = (id.into(), execution.into());
        shoal_agents::saved_agents::seeds::saved_json_into(
            &mut self.database(),
            &space,
            &execution,
            json,
        )
        .unwrap();
    }

    /// Save the last session `json` in the space `id`, as an agent's exit
    /// does.
    pub fn save_last_session(&self, id: &str, json: &str) {
        shoal_agents::saved_agents::seeds::last_session_into(
            &mut self.database(),
            &id.into(),
            json,
        )
        .unwrap();
    }

    /// Forget what `execution` saved.
    pub fn forget_saved(&self, execution: &str) {
        shoal_agents::saved_agents::seeds::forget_in(&mut self.database(), &execution.into())
            .unwrap();
    }

    /// The record of the agent stopped as `execution` in the space `id`,
    /// while it waits for `shoal resume`.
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

    /// What the space `id` keeps saved.
    pub fn saved(&self, id: &str) -> Vec<shoal_core::execution::recovery::SavedEntry> {
        shoal_agents::saved_agents::seeds::saved_in(&self.database(), &id.into()).unwrap()
    }
}

/// The sessions of the commands [`Base::run_chat`] started, which leave the
/// fixture's group, ended as the fixture goes.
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

/// What a process writes to the terminal `master` reads, read in the
/// background until it closes, so the process never blocks on a full one.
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

/// Write `config` after [`NO_HOST_LOAD`] as the global config in `root`.
fn write_global_config(root: &Path, config: &str) {
    fs::create_dir_all(root.join(".config/shoal")).unwrap();
    fs::write(
        root.join(".config/shoal/config.toml"),
        format!("{NO_HOST_LOAD}{config}"),
    )
    .unwrap();
}

/// Create repository `name` in `root` holding `files`, whose `main` is on its
/// origin and whose fetches never reach the network.
fn offline_repository(root: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let repo = repository_with(root, name, files);
    // Model a starting commit already present on a remote, without network I/O.
    git(&repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    // Fetches over SSH, as the daemon's background sync of a GitHub
    // origin a test adds, fail here without reaching the network; a test
    // that serves SSH itself sets its own command.
    support::set_config(&repo, &[("core.sshCommand", "false")]);
    repo
}
