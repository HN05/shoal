//! The command a terminal resumes where an agent ran, once it restored that
//! place after a restart: it carries out the agent's queued restore there.
//! [`docs/design/terminals.md`](../../../docs/design/terminals.md#restored-blocks)
//! says when.
use std::{ffi::OsString, io::Write as _, os::unix::process::CommandExt as _, time::Duration};

use anyhow::Result;
use backon::{BackoffBuilder as _, ExponentialBuilder};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::queue::restore_here::{Declined, RestoreHere};
use shoal_protocol::reach::Question;
use shoal_protocol::space_names::SpaceSelector;

use crate::{caller::Caller, model::Space, terminal::resume_reports};

/// Why this place restores no agent.
pub enum Outcome {
    /// This terminal is no place of a host Shoal knows.
    NoPlace,
    /// Shoal still records the agent's earlier run as running.
    StillRunning,
    Declined {
        reason: Declined,
        space: Option<Box<Space>>,
    },
}

/// Waits for an earlier run's end, which its wrapper reports within seconds
/// of the hangup that ended it.
fn pending_retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_millis(250))
        .with_max_delay(Duration::from_secs(5))
        .with_total_delay(Some(Duration::from_secs(120)))
        .without_max_times()
}

/// Carry out the queued restore of the agent that ran here as `execution`
/// once admission starts it, replacing this process with the restore. It
/// returns only when this place restores no agent.
pub async fn carry(caller: Caller<'_>, execution: &ExecutionId) -> Result<Outcome> {
    let Some(place) = crate::terminal::current_origin(caller.env) else {
        return Ok(Outcome::NoPlace);
    };
    report_resume(caller, execution);
    let mut delays = pending_retries().build();
    loop {
        match crate::client::queue::restore_here(caller.paths, execution, &place).await? {
            RestoreHere::Admitted { space, entry } => {
                let args = [
                    "resume",
                    space.as_str(),
                    "--execution",
                    execution.as_str(),
                    "--focus",
                    "--queue-entry",
                    entry.as_str(),
                ];
                return Err(exec(caller, &args.map(OsString::from)));
            }
            RestoreHere::Pending => match delays.next() {
                Some(delay) => tokio::time::sleep(delay).await,
                None => return Ok(Outcome::StillRunning),
            },
            RestoreHere::Declined { reason, space } => {
                let space = match space {
                    Some(id) => declined_space(caller, &id).await?,
                    None => None,
                };
                return Ok(Outcome::Declined { reason, space });
            }
        }
    }
}

/// The space `id`, as the caller reads it, whose agent the place does not
/// restore.
async fn declined_space(caller: Caller<'_>, id: &SpaceId) -> Result<Option<Box<Space>>> {
    let selector = SpaceSelector::id(id);
    let space = crate::client::spaces::present_space(caller.paths, &selector, Question::Read);
    Ok(space.await?.map(Box::new))
}

/// Resume the stopped agent that ran here as `execution` in `space` in
/// this terminal, as `shoal resume --focus` does, replacing this process.
pub fn resume_stopped(caller: Caller<'_>, space: &Space, execution: &ExecutionId) -> anyhow::Error {
    let args = [
        "resume",
        space.id.as_str(),
        "--execution",
        execution.as_str(),
        "--focus",
    ];
    exec(caller, &args.map(OsString::from))
}

/// Report this command again, so that a restart while it waits resumes it
/// once more.
fn report_resume(caller: Caller<'_>, execution: &ExecutionId) {
    let Ok(cwd) = std::env::current_dir() else {
        return;
    };
    let owner = resume_reports::Owner {
        pid: std::process::id(),
        time: shoal_protocol::time::UnixTime::now().seconds(),
        cwd: &cwd,
    };
    let state = &caller.paths.state;
    if let Some(report) = resume_reports::resume_here(state, caller.env, execution, &owner) {
        let _ = std::io::stdout().write_all(report.as_bytes());
        let _ = std::io::stdout().flush();
    }
}

fn exec(caller: Caller<'_>, args: &[OsString]) -> anyhow::Error {
    let argv = match crate::terminal::shoal_command(caller.paths, args) {
        Ok(argv) => argv,
        Err(error) => return error,
    };
    let mut command = std::process::Command::new(&argv[0]);
    crate::env::hand_down(&mut command);
    let error = command.args(&argv[1..]).exec();
    anyhow::Error::new(error).context("run the agent's restore")
}
