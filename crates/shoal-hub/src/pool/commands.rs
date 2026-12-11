//! The hub's answers to commands on a pooled space, which no machine
//! records yet: it answers them from the pool's record, as the machine of a
//! space would, for a caller whose scope reaches the space.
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

/// What a command does to a pooled space.
pub(super) enum Command {
    Status,
    Rename(shoal_protocol::space_names::SpaceName),
    Prioritize(shoal_protocol::priority::Priority),
    /// Check what a removal would take: nothing but the pooled start.
    CheckRemoval,
    /// Check what a stop would refuse: nothing.
    CheckStop,
    /// Keep the start from every claim until a resume.
    Stop,
    /// Offer a stopped start to the machines again.
    Resume,
    /// Take the start out of the pool, answering as `answer` says; `alone`
    /// where no removal of a space above takes the spaces below it first.
    Remove {
        answer: Removed,
        alone: bool,
    },
    /// Grant the start to the machine `machine` names, which names the
    /// sender's own machine by naming none, else the one the hub's
    /// placement picks, which starts it at once.
    StartNow {
        machine: Option<MachineSelector>,
    },
}

/// How a removal of a pooled space answers.
pub(super) enum Removed {
    /// Once it is gone, as `shoal rm` started it or `shoal queue cancel`
    /// took it out.
    Started,
    /// With the removal's result.
    Result,
}

/// What `operation` asks of the pooled space `space` names, for `caller`.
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

/// Refuse a resume of the pooled space `space` that asks for more than to
/// offer its start to the machines again: it has no execution to pick, no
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

/// Refuse `command` to a caller that may not take it, as a space's own
/// machine refuses it: a read-only scope reads the status alone, and a
/// scoped caller gives at most its own priority.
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

/// Refuse a start ahead of the queue to a caller whose `skip_queue`
/// permission does not let it, as a space's own machine refuses it: one it
/// holds at `direct`, or whose approval its machine vouches for.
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

/// Refuse a `priority` above the caller's own space's, which its machine
/// vouches for, as a space's own machine refuses it. A caller that controls
/// every space gives any.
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

/// The answer to `command` on the pooled space `space`, which the hub's
/// machine `hub` keeps, with what a start that left the pool leaves `links`
/// to take back off the forge.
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

/// Keep the pooled start of `space` from every claim, as a stop on a
/// machine keeps the space whose queued agent it cancels.
fn stop(tx: &Write<'_>, space: &SpaceId) -> Result<Body> {
    waiting(Ok(records::set_stopped(tx, space, true)))?;
    Ok(Body::StoppedSpace(StoppedSpace {
        saved: true,
        ..StoppedSpace::default()
    }))
}

/// Offer the stopped start of `entry` to the machines again; nothing to
/// resume where it waits for them already.
fn resume(tx: &Write<'_>, entry: &PoolEntry) -> Result<Body> {
    if !entry.stopped {
        let space = Selector::from(entry.task.number);
        let reason = format!("space {space} waits in the hub's pool for a machine to claim it");
        return Ok(Body::Resume(ResumeOutcome::Nothing { reason }));
    }
    waiting(Ok(records::set_stopped(tx, &entry.task.space, false)))?;
    Ok(Body::Resume(ResumeOutcome::Pooled))
}

/// Take the pooled space of `entry` out of the pool, answering as `answer`
/// says, `alone` where no removal of a space above takes the spaces below
/// it first, with what its start leaves `links` to take back off the forge.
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

/// Refuse `command` on a pooled CI job's space numbered `number`, which is
/// a task space: only its status, its start now and its removal from the
/// queue act on it.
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

/// Take the ungranted job of `entry` out of the pool, which remembers it
/// for a while, so a report polled meanwhile does not add it back.
fn take_job(tx: &Write<'_>, entry: &PoolEntry) -> Result<()> {
    if let Some(grant) = &entry.grant {
        return waiting(Ok(Found::Granted(grant.machine.clone()))).map(drop);
    }
    let now = crate::time::UnixTime::now();
    super::jobs::records::remove(tx, &entry.task.space, now);
    Ok(())
}

/// The task a change left waiting; refused while a machine records the
/// space of its claim, which then takes the command.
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

/// Where a removal of a pooled space looks for the spaces below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Checked {
    /// On the machines, as their reports list them, and in the pool.
    Everywhere,
    /// In the pool alone.
    Pool,
}

/// Refuse to take the pooled space `space` out of the pool while spaces
/// are below it, as this transaction reads them where `checked` says:
/// that removal confirms none of them, so it would leave them without the
/// space above, or take their work unasked.
pub(super) fn ensure_nothing_below(state: &State, space: &SpaceId, checked: Checked) -> Result<()> {
    let listed = match checked {
        Checked::Everywhere => crate::directory::listed_spaces(state),
        Checked::Pool => Vec::new(),
    };
    let below_machines = (listed.iter())
        .filter(|listed| listed.space.parent.as_ref() == Some(space))
        .map(|listed| {
            format!(
                "{} {}",
                Selector::from(listed.space.number),
                listed.space.name
            )
        });
    let pooled = records::entries(state);
    let below_pool = (pooled.iter())
        .filter(|entry| entry.task.parent.as_ref() == Some(space))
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

/// Refuse a caller that does not control the pooled space of `entry`: a
/// space's process controls it only through the space above it. A caller
/// whose `control_any_space` permission is `propose` is answered with the
/// control it may ask approval for, as a space's own machine answers it.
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
        None => entry.task.parent.iter().collect(),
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
