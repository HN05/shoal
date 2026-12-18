//! `shoal run` apart from its caller: the client hands the run to a runner
//! the daemon starts, then follows it, and the runner runs it as an
//! attached `shoal run` would. `docs/design/queue.md` says what ends a run
//! and how its result arrives.
use std::{
    ffi::OsString,
    os::unix::process::CommandExt as _,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use rustix::fs::FileType;
use shoal_ids::{run_ids::RunId, space_ids::SpaceId};
use shoal_protocol::{
    handed_runs::{HandedRun, Handing, RunOutput, RunResult, StartedRun},
    runs::AdmitAs,
    space_names::SpaceSelector,
    time::UnixTime,
};
use tokio::io::AsyncReadExt as _;

use crate::{caller::Caller, client::connection::CommandPaths, env, execution::CommandRun};

/// How often a following client reads what the run wrote since.
const OUTPUT_POLL: Duration = Duration::from_millis(200);

/// Where a `shoal run` command runs.
#[derive(Debug, PartialEq, Eq)]
pub enum Placement {
    /// In the caller's process tree, ending with it.
    Attached,
    /// In a runner Shoal starts, which the caller follows.
    Handed,
}

/// What ties a `shoal run` command to its caller's process tree.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ties {
    /// The caller asked to keep the run attached.
    pub attached: bool,
    /// The caller's standard input may carry input, such as a terminal or
    /// a pipe, which a runner cannot give the command.
    pub input: bool,
    /// The run is nested in an admitted command, whose admission it shares.
    pub nested: bool,
    /// A word of the command line is not valid Unicode, and the daemon
    /// takes command lines as text.
    pub non_unicode: bool,
}

impl Placement {
    /// Where a run goes that `ties` tie to its caller or not.
    pub fn of(ties: Ties) -> Self {
        match ties.attached || ties.input || ties.nested || ties.non_unicode {
            true => Self::Attached,
            false => Self::Handed,
        }
    }
}

/// Run `command` in `workspace` as `run` says: in a runner, which this
/// process then follows, where [`Placement`] and the daemon say so, else
/// attached.
pub async fn run_command(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    command: Vec<OsString>,
    (run, attached): (CommandRun, bool),
) -> Result<i32> {
    let words: Option<Vec<String>> = (command.iter())
        .map(|word| word.to_str().map(str::to_owned))
        .collect();
    let placement = Placement::of(Ties {
        attached,
        input: stdin_carries_input(),
        nested: caller.env.is_set(env::ADMITTED_RUN),
        non_unicode: words.is_none(),
    });
    if let (Placement::Handed, Some(words)) = (placement, words) {
        let offered = offer(caller, workspace.clone(), words, run.clone()).await?;
        if let Handing::Started(started) = offered {
            return follow_as_waiting(caller, &started);
        }
    }
    crate::execution::run_command(caller, workspace, command, Some(run)).await
}

/// Whether this process's standard input may carry input: it is open and
/// is not `/dev/null`.
fn stdin_carries_input() -> bool {
    let Ok(stdin) = rustix::fs::fstat(std::io::stdin()) else {
        return false;
    };
    let Ok(null) = rustix::fs::stat("/dev/null") else {
        return true;
    };
    let device = FileType::from_raw_mode(stdin.st_mode) == FileType::CharacterDevice;
    !(device && stdin.st_rdev == null.st_rdev)
}

/// Offer `command` in `workspace` to a runner, returning where the daemon
/// put it.
async fn offer(
    caller: Caller<'_>,
    workspace: SpaceSelector,
    command: Vec<String>,
    run: CommandRun,
) -> Result<Handing> {
    let handed = HandedRun {
        command,
        key: run.key,
        configured: run.configured,
        now: run.now,
        directory: run.directory,
        working_directory: std::env::current_dir().context("read the working directory")?,
        env: env::without_secrets(caller.env),
    };
    crate::client::queue::hand_run(caller.paths, workspace, handed).await
}

/// Become the client that follows `started`, marked as a process that only
/// waits, so it keeps no agent working.
fn follow_as_waiting(caller: Caller<'_>, started: &StartedRun) -> Result<i32> {
    let worker = shoal_core::workers::Worker::FollowRun {
        run: &started.run,
        output: &started.output,
    };
    let argv = shoal_core::workers::internal_command(caller.paths, false, worker)?;
    let error = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .env(env::WAITING_HOOK, "1")
        .exec();
    Err(error).context("follow the run handed to a runner")
}

/// Print what the run `run` writes to the files of `output`, each to this
/// process's stream of the same name, until it ends, and return its exit
/// code.
pub async fn follow(paths: &CommandPaths, run: RunId, output: RunOutput) -> Result<i32> {
    let mut stdout = Tailed::open(&output.stdout, Stream::Stdout).await?;
    let mut stderr = Tailed::open(&output.stderr, Stream::Stderr).await?;
    let mut ended = std::pin::pin!(crate::client::queue::follow_run(paths, &run));
    let mut poll = tokio::time::interval(OUTPUT_POLL);
    let result = loop {
        tokio::select! {
            result = &mut ended => break result?,
            _ = poll.tick() => {
                stdout.copy_new().await?;
                stderr.copy_new().await?;
            }
        }
    };
    stdout.copy_new().await?;
    stderr.copy_new().await?;
    Ok(result.code)
}

#[derive(Clone, Copy)]
enum Stream {
    Stdout,
    Stderr,
}

/// An output file of a run, which a following client copies to `stream`.
struct Tailed {
    file: tokio::fs::File,
    stream: Stream,
}

impl Tailed {
    async fn open(path: &Path, stream: Stream) -> Result<Self> {
        let file = tokio::fs::File::open(path)
            .await
            .with_context(|| format!("open the output of the run at {}", path.display()))?;
        Ok(Self { file, stream })
    }

    /// Copy what the file holds past what was read of it to its stream.
    async fn copy_new(&mut self) -> Result<()> {
        let mut read = Vec::new();
        self.file.read_to_end(&mut read).await?;
        if read.is_empty() {
            return Ok(());
        }
        match self.stream {
            Stream::Stdout => write_all(std::io::stdout().lock(), &read),
            Stream::Stderr => write_all(std::io::stderr().lock(), &read),
        }
    }
}

fn write_all(mut stream: impl std::io::Write, bytes: &[u8]) -> Result<()> {
    stream.write_all(bytes)?;
    stream.flush()?;
    Ok(())
}

/// Run `command` in `workspace` as the runner of `run`, writing to this
/// process's output, which the daemon pointed at the run's output files,
/// then report how it ended.
pub async fn serve(
    caller: Caller<'_>,
    (run, workspace): (RunId, SpaceId),
    command: Vec<OsString>,
    (command_run, arrived_at): (CommandRun, Option<UnixTime>),
) -> Result<i32> {
    let started = Instant::now();
    let workspace = SpaceSelector::Id(workspace);
    let first = arrived_at.map_or(AdmitAs::New, |at| AdmitAs::Arrived { at });
    let ran = crate::execution::run_command_as(caller, workspace, command, (command_run, first));
    let ran = ran.await;
    let code = ran.unwrap_or_else(|error| {
        eprintln!("shoal: {error:#}");
        1
    });
    let result = RunResult {
        code,
        seconds: started.elapsed().as_secs(),
    };
    report_end(caller.paths, &run, result).await?;
    Ok(code)
}

/// Tell the daemon that `run` ended with `result`, retrying while it
/// restarts.
async fn report_end(paths: &CommandPaths, run: &RunId, result: RunResult) -> Result<()> {
    let report = || crate::client::queue::end_run(paths, run.clone(), result);
    crate::client::connection::after_restart(report)
        .await
        .with_context(|| format!("report the end of run {run}"))
}

#[cfg(test)]
mod tests;
