use std::{
    ffi::OsString,
    io::Write as _,
    os::unix::process::CommandExt as _,
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use rustix::fs::FileType;
use shoal_ids::{run_ids::RunId, space_ids::SpaceId};
use shoal_protocol::{
    handed_runs::{HandedRun, Handing, RunEnd, RunOutput, RunResult, StartedRun},
    runs::AdmitAs,
    space_names::SpaceSelector,
    time::UnixTime,
};
use tokio::io::AsyncReadExt as _;

use shoal_core::backoff::Backoff;

use crate::{caller::Caller, client::connection::CommandPaths, env, execution::CommandRun};

const OUTPUT_POLL: Duration = Duration::from_millis(200);

/// The waits between a runner's attempts to record its run's end where both
/// its result file and the daemon refused it.
const END_RETRY: Backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(60));

#[derive(Debug, PartialEq, Eq)]
pub enum Placement {
    Attached,
    Handed,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Ties {
    pub attached: bool,
    /// Such as a terminal or a pipe, which a runner cannot give the command.
    pub input: bool,
    /// The run shares the admission of the admitted command it is nested in.
    pub nested: bool,
    /// The daemon takes command lines as text.
    pub non_unicode: bool,
}

impl Placement {
    pub fn of(ties: Ties) -> Self {
        match ties.attached || ties.input || ties.nested || ties.non_unicode {
            true => Self::Attached,
            false => Self::Handed,
        }
    }
}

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

/// Marked as a process that only waits, so it keeps no agent working.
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

pub async fn follow(paths: &CommandPaths, run: RunId, output: RunOutput) -> Result<i32> {
    let mut stdout = Tailed::open(&output.stdout, Stream::Stdout).await?;
    let mut stderr = Tailed::open(&output.stderr, Stream::Stderr).await?;
    let mut ended = std::pin::pin!(crate::client::queue::follow_run(paths, &run));
    let mut poll = tokio::time::interval(OUTPUT_POLL);
    let end = loop {
        tokio::select! {
            end = &mut ended => break end?,
            _ = poll.tick() => {
                stdout.copy_new().await?;
                stderr.copy_new().await?;
            }
        }
    };
    stdout.copy_new().await?;
    stderr.copy_new().await?;
    if let RunEnd::Lost { .. } = end {
        eprintln!("shoal: the command's runner exited without recording its result");
    }
    Ok(end.exit_code())
}

#[derive(Clone, Copy)]
enum Stream {
    Stdout,
    Stderr,
}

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

/// The daemon pointed this process's output at the run's output files, and
/// reads the run's result from `result` should this runner exit without
/// reporting it.
pub async fn serve(
    caller: Caller<'_>,
    (run, workspace, result_file): (RunId, SpaceId, &Path),
    command: Vec<OsString>,
    (command_run, arrived_at): (CommandRun, Option<UnixTime>),
) -> Result<i32> {
    let started = Instant::now();
    let workspace = SpaceSelector::Id(workspace);
    let first = arrived_at.map_or(AdmitAs::New, |at| AdmitAs::Arrived { at });
    let handed = Some(run.clone());
    let ran =
        crate::execution::run_command_as(caller, workspace, command, (command_run, first), handed);
    let code = match ran.await {
        Ok(crate::execution::Ran::Exited(code)) => code,
        // The daemon ended the run as it kept the command, and refuses a
        // report now that it revoked the run's scope.
        Ok(crate::execution::Ran::Kept(code)) => return Ok(code),
        Err(error) => {
            eprintln!("shoal: {error:#}");
            1
        }
    };
    let result = RunResult {
        code,
        seconds: started.elapsed().as_secs(),
    };
    record_end(caller.paths, (&run, result_file), result).await;
    Ok(code)
}

/// Write `result` to `file`, then report it, until either takes it.
async fn record_end(paths: &CommandPaths, (run, file): (&RunId, &Path), result: RunResult) {
    let attempt = || async move {
        let written = shoal_core::run_results::write(file, result);
        let reported = report_end(paths, run, result).await;
        let next = after_recording(written.is_ok(), reported.is_ok());
        let errors: Vec<_> = [written.err(), reported.err()]
            .into_iter()
            .flatten()
            .map(|error| format!("{error:#}"))
            .collect();
        match next {
            AfterRecording::Exit => Ok(()),
            AfterRecording::ExitUnreported => {
                let errors = errors.join("; ");
                note(&format!(
                    "{errors}; Shoal reads the result once this runner exits"
                ));
                Ok(())
            }
            AfterRecording::Retry => Err(errors.join("; ")),
        }
    };
    let failed = |errors: String| note(&format!("{errors}; trying again"));
    END_RETRY.until_ok(attempt, failed).await;
}

/// What a runner does once it tried to write its result and report it.
#[derive(Debug, PartialEq, Eq)]
enum AfterRecording {
    /// The daemon recorded the end.
    Exit,
    /// The daemon missed the report, and reads the written result once
    /// this runner exits.
    ExitUnreported,
    /// Nothing holds the result yet.
    Retry,
}

fn after_recording(written: bool, reported: bool) -> AfterRecording {
    match (written, reported) {
        (_, true) => AfterRecording::Exit,
        (true, false) => AfterRecording::ExitUnreported,
        (false, false) => AfterRecording::Retry,
    }
}

/// Print `message` to the run's standard error, unless the disk is too full
/// to take it.
fn note(message: &str) {
    let _ = writeln!(std::io::stderr().lock(), "shoal: {message}");
}

/// Retries while the daemon restarts.
async fn report_end(paths: &CommandPaths, run: &RunId, result: RunResult) -> Result<()> {
    let report = || crate::client::queue::end_run(paths, run.clone(), result);
    crate::client::connection::after_restart(report)
        .await
        .with_context(|| format!("report the end of run {run}"))
}

#[cfg(test)]
mod tests;
