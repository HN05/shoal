//! One-shot agent runs: an AI tool's command started without a terminal.
//! Each runs as a process group of its own, which is killed when the run
//! times out, is cancelled or is dropped.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use anyhow::{Context, Result};
use rustix::{
    io::Errno,
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid},
};
use shoal_protocol::executions::Tier;
use tokio::{process::Command, sync::watch};

use crate::{
    agent::{Agent, ModelChoice},
    ai,
    config::Effective,
    env, log, process,
};

pub struct AgentCommand {
    pub argv: Vec<OsString>,
    pub environment: BTreeMap<String, OsString>,
    pub remove: BTreeSet<String>,
}

pub fn agent_command(
    settings: &Effective,
    agent: &Agent,
    model: &ModelChoice,
    args: Vec<OsString>,
    configured: &BTreeMap<String, OsString>,
    home: &Path,
) -> Result<AgentCommand> {
    let tool = settings
        .tools
        .get(agent.name())
        .with_context(|| format!("no AI tool runs {agent}"))?;
    let launcher = settings
        .launchers
        .get(agent.name())
        .with_context(|| format!("{agent} has no launcher"))?;
    let selection = tool
        .launch
        .arguments
        .model_args(model)
        .map_err(|template| anyhow::anyhow!("{agent} has no {template} for {model:?}"))?;
    let launch = tool.launch.environment_with(model);
    let mut environment = configured.clone();
    launch.layer(&mut environment, home);
    Ok(AgentCommand {
        argv: ai::oneshot_command(launcher, selection.into_iter().chain(args).collect()),
        environment,
        remove: launch.remove,
    })
}

pub struct Runs {
    unfinished: std::sync::Mutex<HashMap<PathBuf, Step>>,
    inventories: process::identity::Inventories,
    #[cfg(test)]
    pub fail_inventory: std::sync::atomic::AtomicBool,
}

impl Runs {
    pub fn new(inventories: process::identity::Inventories) -> Self {
        Self {
            unfinished: Default::default(),
            inventories,
            #[cfg(test)]
            fail_inventory: Default::default(),
        }
    }

    pub async fn stop_all(&self) {
        let unfinished: Vec<PathBuf> = self.unfinished.lock().unwrap().keys().cloned().collect();
        for files in unfinished {
            match self.stop_leftovers(&files).await {
                Ok(()) => self.end(&files),
                Err(error) => log!(
                    "stopping what the run in {} left: {error:#}",
                    files.display()
                ),
            }
        }
    }

    /// Records that the run in `files` reached `step`, which keeps it
    /// unfinished until [`Runs::end`].
    pub fn reach(&self, files: &Path, step: Step) {
        self.unfinished
            .lock()
            .unwrap()
            .insert(files.to_owned(), step);
    }

    pub fn unfinished(&self) -> HashSet<String> {
        (self.unfinished.lock().unwrap().keys())
            .map(|files| files.to_string_lossy().into_owned())
            .collect()
    }

    #[cfg(test)]
    pub fn steps(&self) -> HashMap<PathBuf, Step> {
        self.unfinished.lock().unwrap().clone()
    }

    fn end(&self, files: &Path) {
        self.unfinished.lock().unwrap().remove(files);
    }

    /// Stops every process carrying the run's marker or started by one that
    /// did, verified by identity. Anyone else's process, such as a shell in
    /// the run's directory, is left alone.
    pub async fn stop_leftovers(&self, files: &Path) -> Result<()> {
        #[cfg(test)]
        anyhow::ensure!(
            !self
                .fail_inventory
                .load(std::sync::atomic::Ordering::SeqCst),
            "process inventory failed"
        );
        stop_marked(&self.inventories, files).await
    }
}

#[derive(Debug)]
pub struct LeftRunning;

impl std::fmt::Display for LeftRunning {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the run's processes could not be proven stopped")
    }
}

pub struct Run<'a> {
    pub runs: &'a Runs,
    pub inherited: &'a env::Environment,
    pub command: &'a AgentCommand,
    pub directory: &'a Path,
    /// Where its standard output and error go, which also marks its
    /// processes; see [`Runs::stop_leftovers`].
    pub files: &'a Path,
    pub timeout: Duration,
}

/// How far an unfinished run has come, which names where a run that never
/// finishes stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Starting,
    Running {
        pid: i32,
    },
    /// The agent exited, timed out or was cancelled; its group is being
    /// killed and the agent reaped.
    Ended,
    StoppingLeftovers,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    Exited { success: bool },
    TimedOut,
    Cancelled,
}

/// A [`LeftRunning`] error means that what the run left could not be
/// stopped, so the run stays tracked.
pub async fn run(run: &Run<'_>, cancel: &mut watch::Receiver<bool>) -> Result<Ended> {
    run.runs.reach(run.files, Step::Starting);
    let ended = run_group(run, cancel).await;
    run.runs.reach(run.files, Step::StoppingLeftovers);
    run.runs
        .stop_leftovers(run.files)
        .await
        .map_err(|error| error.context(LeftRunning))?;
    run.runs.end(run.files);
    ended
}

async fn run_group(run: &Run<'_>, cancel: &mut watch::Receiver<bool>) -> Result<Ended> {
    let launcher = shoal_core::service::work::launch::launcher(Tier::Agent, run.inherited).await;
    let mut child = command(run, launcher)?.spawn().context("start the agent")?;
    let group = child.id().context("agent process ID unavailable")? as i32;
    run.runs.reach(run.files, Step::Running { pid: group });
    // Dropping the run, as a daemon stop does, kills its whole group.
    let mut guard = GroupGuard(Some(group));
    // The leader stays unreaped until its group is killed, so its ID names
    // this group alone when the signal is sent.
    let ended = tokio::select! {
        exited = tokio::time::timeout(run.timeout, exited_unreaped(group)) => match exited {
            Ok(exited) => exited.map(|()| None).map_err(anyhow::Error::from),
            Err(_) => Ok(Some(Ended::TimedOut)),
        },
        _ = cancel.wait_for(|cancelled| *cancelled) => Ok(Some(Ended::Cancelled)),
    };
    run.runs.reach(run.files, Step::Ended);
    kill_group(group);
    let status = child.wait().await;
    // Once reaped, the ID may name another group.
    guard.0 = None;
    match ended? {
        Some(stopped) => Ok(stopped),
        None => Ok(Ended::Exited {
            success: status?.success(),
        }),
    }
}

pub fn stdout(files: &Path) -> PathBuf {
    files.join("stdout")
}

pub fn stderr(files: &Path) -> PathBuf {
    files.join("stderr")
}

/// Rounds of stopping after which processes a run left that keep appearing
/// count as running on.
const STOP_ROUNDS: usize = 5;

async fn stop_marked(inventories: &process::identity::Inventories, files: &Path) -> Result<()> {
    let run = files.to_string_lossy().into_owned();
    for _ in 0..STOP_ROUNDS {
        let left = inventories.scan_oneshot_runs([run.clone()].into()).await?;
        if left.is_empty() {
            return Ok(());
        }
        log!(
            "stopping {} agent processes the run in {} left",
            left.len(),
            files.display()
        );
        process::identity::stop_verified(&left).await?;
    }
    anyhow::bail!(
        "processes of the run in {} kept appearing while it was stopped",
        files.display()
    )
}

const EXIT_POLL: Duration = Duration::from_millis(100);

/// Wait for the child `pid` to exit without reaping it, so its ID still
/// names its process group until the caller reaps it. It polls rather than
/// blocking a thread, so a paused clock can drive the timeout in tests.
async fn exited_unreaped(pid: i32) -> std::io::Result<()> {
    let pid = Pid::from_raw(pid).ok_or(Errno::INVAL)?;
    while !has_exited(pid)? {
        tokio::time::sleep(EXIT_POLL).await;
    }
    Ok(())
}

fn has_exited(pid: Pid) -> std::io::Result<bool> {
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG;
    loop {
        match waitid(WaitId::Pid(pid), options) {
            Ok(exited) => return Ok(exited.is_some()),
            Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

fn command(run: &Run, launcher: &[std::ffi::OsString]) -> Result<Command> {
    let (program, args) = run
        .command
        .argv
        .split_first()
        .context("empty agent command")?;
    let mut command = Command::new(program);
    command.args(args);
    env::hand_down(command.as_std_mut());
    env::without_shoal_variables(command.as_std_mut(), run.inherited);
    env::without_inherited_secrets(command.as_std_mut(), run.inherited);
    env::apply_configured(&mut command, &run.command.environment);
    for name in &run.command.remove {
        command.env_remove(name);
    }
    command.env(env::ONESHOT_RUN, run.files);
    command.current_dir(run.directory);
    let mut command = shoal_core::service::work::launch::launched(command, launcher, None);
    shoal_core::process::tier::start_at(&mut command, Tier::Agent);
    command
        .stdin(Stdio::null())
        .stdout(fs::File::create(stdout(run.files))?)
        .stderr(fs::File::create(stderr(run.files))?)
        .process_group(0)
        .kill_on_drop(true);
    Ok(command)
}

pub fn read_bounded(path: &Path, limit: u64) -> std::io::Result<Option<Vec<u8>>> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.len() > limit => Ok(None),
        Ok(_) => fs::read(path).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn read_head(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut head = Vec::new();
    fs::File::open(path)?.take(limit).read_to_end(&mut head)?;
    Ok(head)
}

pub fn read_tail(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(path)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(limit)))?;
    let mut tail = Vec::new();
    file.take(limit).read_to_end(&mut tail)?;
    Ok(tail)
}

/// Kills a run's process group when dropped before its leader is reaped,
/// while the ID still names that group alone.
struct GroupGuard(Option<i32>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            kill_group(group);
        }
    }
}

fn kill_group(group: i32) {
    if let Some(group) = Pid::from_raw(group) {
        let _ = kill_process_group(group, Signal::KILL);
    }
}

#[cfg(test)]
mod tests;
