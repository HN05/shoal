use anyhow::{Result, ensure};
use shoal_daemon_base::callers::reach::{Answer, Placement, Question, Stances};
use shoal_protocol::{
    approvals::OutsideReach,
    config::permissions::{Acting, PermissionKey},
    hub::{directory::Directory, pool::PoolEntry, routing::Vouched},
    model::AgentResume,
    protocol::{AgentMethod, Body, Operation, QueueMethod, RemovalMethod, SpaceMethod},
    space_names::SpaceSelector,
};

use super::{Command, Removed};
use crate::{
    refusal::{Reason, Refusal},
    tree::reaches_in,
};

pub(in crate::pool) fn command(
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
        Operation::Agent(AgentMethod::Progress { .. }) => Command::Progress,
        Operation::Space(SpaceMethod::SpaceStatus { .. }) => Command::Status,
        Operation::Space(SpaceMethod::SetSpace { change, .. }) => Command::Set(change.checked()?),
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
            !vouched.read_only || matches!(command, Command::Status | Command::Progress),
            "a read-only scope only reads; this request would change something"
        );
    }
    match command {
        Command::Set(change) => change
            .priority
            .map_or(Ok(()), |priority| ensure_gives(caller, priority)),
        Command::StartNow { .. } => ensure_ahead_of_queue(caller),
        Command::Status
        | Command::Progress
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

pub(in crate::pool) fn ensure_reached(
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
