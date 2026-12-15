use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::{
        MachineSelector, Member,
        pool::{PoolAnswer, PoolEntry},
    },
    model::{ResumeOutcome, StoppedSpace},
    protocol::{Body, SpaceChange},
    removal::{BranchOutcome, RemovalResult},
    status::ReportedStatus,
};
use shoal_selectors::Selector;
use shoal_store::{State, Write};

use super::records::{self, Found};
use crate::{
    daemon::{LeftPool, LinkRecords},
    refusal::{Reason, Refusal},
};

mod editing;
mod progress;
mod request;

pub(super) use editing::blocker_repository;
pub(super) use request::{command, ensure_reached};

pub(super) enum Command {
    Status,
    Progress,
    Set(SpaceChange),
    CheckRemoval,
    CheckStop,
    Stop,
    Resume,
    Remove { answer: Removed, alone: bool },
    StartNow { machine: Option<MachineSelector> },
}

pub(super) enum Removed {
    Started,
    Result,
}

pub(super) fn answer(
    tx: &Write<'_>,
    (hub, links): (&Member, &dyn LinkRecords),
    space: &shoal_ids::space_ids::SpaceId,
    command: Command,
) -> Result<(Body, Option<LeftPool>)> {
    let entry = match records::entry_of(&tx.state(), space) {
        Some(entry) => entry,
        None => return waiting(Ok(Found::Absent)).map(|_| (Body::Ok, None)),
    };
    if entry.task.job().is_some() {
        ensure_takes_a_job(&command, entry.task.number)?;
    }
    let listed = |task: &shoal_protocol::hub::pool::PooledTask| {
        let entry = PoolEntry {
            task: task.clone(),
            ..entry.clone()
        };
        let mut listed = entry.listed(&hub.id);
        listed.space.progress = progress::progress(&tx.state(), task);
        listed
    };
    let body = match command {
        Command::Status => Body::ReportedStatus(Box::new(ReportedStatus {
            space: listed(&entry.task),
            machine: hub.clone(),
            pooled: true,
        })),
        Command::Progress => Body::Progress(progress::progress(&tx.state(), &entry.task)),
        Command::CheckRemoval => {
            ensure_nothing_below(&tx.state(), space, Checked::Everywhere)?;
            Body::PooledSpace(Box::new(PoolAnswer {
                space: listed(&entry.task),
                previous_name: None,
                granted_to: None,
            }))
        }
        Command::CheckStop => Body::Ok,
        Command::Stop => stop(tx, space)?,
        Command::Resume => resume(tx, &entry)?,
        Command::Set(change) => {
            let previous_name = change.name.as_ref().map(|_| entry.task.name.clone());
            let updated = editing::set(tx, hub, &entry, change)?;
            Body::PooledSpace(Box::new(PoolAnswer {
                space: listed(&updated),
                previous_name,
                granted_to: None,
            }))
        }
        // The hub grants the start to a machine outside this transaction.
        Command::StartNow { .. } => {
            anyhow::bail!("a start of space {space} now is no change of its pool's record")
        }
        Command::Remove { answer, alone } => return remove(tx, links, &entry, (answer, alone)),
    };
    Ok((body, None))
}

fn stop(tx: &Write<'_>, space: &SpaceId) -> Result<Body> {
    waiting(Ok(records::set_stopped(tx, space, true)))?;
    Ok(Body::StoppedSpace(StoppedSpace {
        saved: true,
        ..StoppedSpace::default()
    }))
}

fn resume(tx: &Write<'_>, entry: &PoolEntry) -> Result<Body> {
    if !entry.stopped {
        let space = Selector::from(entry.task.number);
        let reason = format!("space {space} waits in the hub's pool for a machine to claim it");
        return Ok(Body::Resume(ResumeOutcome::Nothing { reason }));
    }
    waiting(Ok(records::set_stopped(tx, &entry.task.space, false)))?;
    Ok(Body::Resume(ResumeOutcome::Pooled))
}

fn remove(
    tx: &Write<'_>,
    links: &dyn LinkRecords,
    entry: &PoolEntry,
    (answer, alone): (Removed, bool),
) -> Result<(Body, Option<LeftPool>)> {
    let space = &entry.task.space;
    // A removal of the space above took the spaces below first, and the
    // machines' reports of those may lag, so it checks the pool's alone.
    let checked = if alone {
        Checked::Everywhere
    } else {
        Checked::Pool
    };
    ensure_nothing_below(&tx.state(), space, checked)?;
    let left = match entry.task.job() {
        Some(_) => take_job(tx, entry).map(|()| None)?,
        None => links.release_issues(tx, &waiting(records::take(tx, space))?)?,
    };
    let body = match answer {
        Removed::Started => Body::Ok,
        Removed::Result => Body::RemovalResult(RemovalResult {
            removed: true,
            branch: None,
            branch_outcome: BranchOutcome::NotAttempted,
            hook_error: None,
            children: Vec::new(),
        }),
    };
    Ok((body, left))
}

fn ensure_takes_a_job(command: &Command, number: shoal_ids::space_ids::SpaceNumber) -> Result<()> {
    match command {
        Command::Status
        | Command::CheckRemoval
        | Command::Remove { .. }
        | Command::StartNow { .. } => Ok(()),
        Command::Progress
        | Command::Set(_)
        | Command::CheckStop
        | Command::Stop
        | Command::Resume => Err(shoal_protocol::model::SpaceTask::CiJob.refusal(number)),
    }
}

/// The pool remembers the job for a while, so a report polled meanwhile does not add it back.
fn take_job(tx: &Write<'_>, entry: &PoolEntry) -> Result<()> {
    if let Some(grant) = &entry.grant {
        return waiting(Ok(Found::Granted(grant.machine.clone()))).map(drop);
    }
    let now = crate::time::UnixTime::now();
    super::jobs::records::remove(tx, &entry.task.space, now);
    Ok(())
}

fn waiting(found: Result<Found>) -> Result<shoal_protocol::hub::pool::PooledTask> {
    match found? {
        Found::Waiting(task) => Ok(*task),
        Found::Granted(machine) => {
            let message = format!(
                "machine {machine} claimed the space from the hub's pool and records it now; run this again in a moment"
            );
            Err(Refusal::new(Reason::NotReady, message).into())
        }
        Found::Absent => {
            let message = "the space left the hub's pool meanwhile".to_owned();
            Err(Refusal::new(Reason::NotFound, message).into())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Checked {
    Everywhere,
    Pool,
}

/// The removal confirms none of the spaces below, so it would leave them without the
/// space above, or take their work unasked.
pub(super) fn ensure_nothing_below(state: &State, space: &SpaceId, checked: Checked) -> Result<()> {
    let listed = match checked {
        Checked::Everywhere => crate::directory::listed_spaces(state),
        Checked::Pool => Vec::new(),
    };
    let below_machines = (listed.iter())
        .filter(|listed| &listed.space.parent == space)
        .map(|listed| {
            format!(
                "{} {}",
                Selector::from(listed.space.number),
                listed.space.name
            )
        });
    let pooled = records::entries(state);
    let below_pool = (pooled.iter())
        .filter(|entry| &entry.task.parent == space)
        .map(|entry| format!("{} {}", Selector::from(entry.task.number), entry.task.name));
    let below: Vec<String> = below_machines.chain(below_pool).collect();
    if below.is_empty() {
        return Ok(());
    }
    let number = records::entry_of(state, space).map_or_else(String::new, |entry| {
        Selector::from(entry.task.number).to_string()
    });
    let message = format!(
        "space {number} has spaces below it ({}); remove those first",
        below.join(", ")
    );
    Err(Refusal::new(Reason::UnsavedWork, message).into())
}

#[cfg(test)]
pub(super) mod tests;
