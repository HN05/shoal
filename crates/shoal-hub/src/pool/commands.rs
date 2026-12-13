use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::{Answer, Placement, Question, Stances};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    approvals::OutsideReach,
    config::permissions::{Acting, PermissionKey},
    hub::{
        MachineSelector, Member,
        directory::Directory,
        pool::{PoolAnswer, PoolEntry},
        routing::Vouched,
    },
    model::{AgentResume, ResumeOutcome, StoppedSpace},
    priority::Prioritized,
    protocol::{AgentMethod, Body, Operation, QueueMethod, RemovalMethod, SpaceMethod},
    removal::{BranchOutcome, RemovalResult},
    space_names::SpaceSelector,
    status::ReportedStatus,
};
use shoal_selectors::Selector;
use shoal_store::{State, Write};

use super::records::{self, Found};
use crate::{
    daemon::{LeftPool, LinkRecords},
    refusal::{Reason, Refusal},
    tree::reaches_in,
};

pub(super) enum Command {
    Status,
    Rename(shoal_protocol::space_names::SpaceName),
    Prioritize(shoal_protocol::priority::Priority),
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

pub(super) fn command(
    operation: &Operation,
    space: &SpaceSelector,
    caller: &Vouched,
) -> Result<Command> {
    let command = parsed(operation, space)?;
    ensure_permitted(caller, &command)?;
    Ok(command)
}

fn parsed(operation: &Operation, space: &SpaceSelector) -> Result<Command> {
    Ok(match operation {
        Operation::Space(SpaceMethod::SpaceStatus { .. }) => Command::Status,
        // A request's name reads as sent, so the rule applies here.
        Operation::Space(SpaceMethod::RenameSpace { name, .. }) => Command::Rename(name.checked()?),
        Operation::Queue(QueueMethod::SetPriority { priority, .. }) => {
            Command::Prioritize(*priority)
        }
        Operation::Removal(RemovalMethod::CheckRemoval { .. }) => Command::CheckRemoval,
        Operation::Removal(RemovalMethod::CheckStop { .. }) => Command::CheckStop,
        Operation::Removal(RemovalMethod::StopSpace { .. }) => Command::Stop,
        Operation::Agent(AgentMethod::ResumeAgent { resume, .. }) => {
            ensure_offers_only(resume, space)?;
            Command::Resume
        }
        Operation::Removal(RemovalMethod::StartRemoval { .. })
        | Operation::Queue(QueueMethod::CancelPooled { .. }) => Command::Remove {
            answer: Removed::Started,
            alone: true,
        },
        Operation::Queue(QueueMethod::GrantPooled { machine, .. }) => Command::StartNow {
            machine: machine.clone(),
        },
        Operation::Removal(RemovalMethod::RemoveSpace { above, .. }) => Command::Remove {
            answer: Removed::Result,
            alone: above.is_none(),
        },
        _ => {
            let message = format!(
                "space {space} waits in the hub's pool for a machine to claim it, and this command acts on it once a machine records it"
            );
            return Err(Refusal::new(Reason::NotReady, message).into());
        }
    })
}

/// A pooled space has no execution to pick, no
/// agent whose permissions change, and `queue start` starts it now.
fn ensure_offers_only(resume: &AgentResume, space: &SpaceSelector) -> Result<()> {
    if resume.executions.is_empty() && !resume.now && resume.change.is_none() {
        return Ok(());
    }
    let message = format!(
        "space {space} waits in the hub's pool, where a resume only offers its start to the machines again; leave out --now, --execution and --permission, and start it now with shoal queue start {space}"
    );
    Err(Refusal::new(Reason::NotReady, message).into())
}

fn ensure_permitted(caller: &Vouched, command: &Command) -> Result<()> {
    if let Vouched::Space(vouched) = caller {
        ensure!(
            !vouched.read_only || matches!(command, Command::Status),
            "a read-only scope only reads; this request would change something"
        );
    }
    match command {
        Command::Prioritize(priority) => ensure_gives(caller, *priority),
        Command::StartNow { .. } => ensure_ahead_of_queue(caller),
        Command::Status
        | Command::Rename(_)
        | Command::CheckRemoval
        | Command::CheckStop
        | Command::Stop
        | Command::Resume
        | Command::Remove { .. } => Ok(()),
    }
}

fn ensure_ahead_of_queue(caller: &Vouched) -> Result<()> {
    let Vouched::Space(vouched) = caller else {
        return Ok(());
    };
    let granted =
        (vouched.granted.as_ref()).is_some_and(|grant| grant.takes(PermissionKey::SkipQueue));
    ensure!(
        granted || vouched.permissions.acting(PermissionKey::SkipQueue) == Acting::Direct,
        "this space's skip_queue permission does not let it start work ahead of the queue"
    );
    Ok(())
}

fn ensure_gives(caller: &Vouched, priority: shoal_protocol::priority::Priority) -> Result<()> {
    let Vouched::Space(vouched) = caller else {
        return Ok(());
    };
    if vouched.controls_every_space {
        return Ok(());
    }
    ensure!(
        priority <= vouched.priority,
        "scoped processes give a priority of at most their own space's, {}",
        vouched.priority
    );
    Ok(())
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
        entry.listed(&hub.id)
    };
    let body = match command {
        Command::Status => Body::ReportedStatus(Box::new(ReportedStatus {
            space: listed(&entry.task),
            machine: hub.clone(),
            pooled: true,
        })),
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
        Command::Rename(name) => {
            let previous_name = entry.task.name.clone();
            let renamed = waiting(records::change(tx, space, |task| Some(task.named(name))))?;
            Body::PooledSpace(Box::new(PoolAnswer {
                space: listed(&renamed),
                previous_name: Some(previous_name),
                granted_to: None,
            }))
        }
        Command::Prioritize(priority) => {
            let task = waiting(records::change(tx, space, |task| {
                Some(task.at_priority(priority))
            }))?;
            Body::Prioritized(Prioritized {
                space: task.name,
                priority,
            })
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
        Command::Rename(_)
        | Command::Prioritize(_)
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

pub(super) fn ensure_reached(
    directory: &Directory,
    entry: &PoolEntry,
    caller: &Vouched,
    space: &SpaceSelector,
) -> Result<Option<Body>> {
    let Vouched::Space(vouched) = caller else {
        return Ok(None);
    };
    let pooled = &entry.task.space;
    // A pooled space is reached through the space above it, and a CI job
    // through the spaces its run is for, as on a machine.
    let run_spaces = (entry.task.job().into_iter()).flat_map(|job| &job.space_ids);
    let through: Vec<&shoal_ids::space_ids::SpaceId> = match entry.task.job() {
        Some(_) => run_spaces.collect(),
        None => vec![&entry.task.parent],
    };
    let reaches = |root: &shoal_ids::space_ids::SpaceId| {
        root == pooled || (through.iter()).any(|above| reaches_in(directory, root, above))
    };
    let placement = Placement {
        own_subtree: reaches(&vouched.space),
        ..Placement::granted(vouched.granted.as_deref(), |spaces| {
            spaces.iter().any(reaches)
        })
    };
    let message = format!("space {space} is outside this space's scope");
    match Stances::vouched(vouched).answer(Question::Control, placement) {
        Answer::Yes => Ok(None),
        Answer::Ask(_) => {
            let asking = OutsideReach::asking(Question::Control, pooled.clone(), &message);
            Ok(Some(Body::OutsideReach(asking)))
        }
        Answer::No => Err(Refusal::new(Reason::NotFound, message).into()),
    }
}

#[cfg(test)]
pub(super) mod tests;
