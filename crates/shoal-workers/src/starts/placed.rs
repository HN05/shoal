//! A start whose agent runs in its caller: here, in a place beside its
//! terminal, or in this process.
use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;
use shoal_protocol::{
    protocol::{Launched, Started},
    space_names::SpaceSelector,
};

use super::{Starting, follow_preparation, run::run_entry, shell_in, unprepared};
use crate::{
    agents::HomeRecords,
    client::output::{self, spaces::StartedBeside},
    hosting,
    model::{QueueEntry, Space},
    protocol::ConfigTarget,
    state::QueueState,
    terminal::place_plan::{PlaceHandoff, PlacePlan},
    terminal::{PlaceName, Placement},
};

pub use shoal_protocol::launches::placing::Attach;

/// The space a launch recorded for a caller that runs its agent: the
/// operation preparing it, when it is a workspace that needs one, and its
/// agent's entry, if it starts one.
pub struct Placed {
    pub space: Box<Space>,
    pub operation: Option<String>,
    pub entry: Option<Box<QueueEntry>>,
    /// The launch creates the workspace, whose checkout's files may not
    /// be there yet, rather than reopening one.
    pub new_workspace: bool,
}

impl Placed {
    /// Whose settings place the space: a new workspace's checkout may not
    /// hold its files yet, its config among them, so its repository's do,
    /// as for a start that creates it. A reopened workspace keeps its own.
    fn settings_target(&self) -> ConfigTarget {
        match self.space.to_workspace() {
            Some(workspace) if self.new_workspace => {
                ConfigTarget::Repository(workspace.repository_id().into())
            }
            _ => ConfigTarget::space(&self.space),
        }
    }

    /// The space `launched` recorded, with what follows its recording.
    pub fn of(launched: Launched) -> Self {
        let (operation, new_workspace) = match launched.start {
            Started::Preparing { operation, reused } => (operation, !reused),
            Started::Worker | Started::Queued { .. } | Started::Detached(_) => (None, false),
        };
        Self {
            space: launched.space,
            operation,
            entry: launched.entry,
            new_workspace,
        }
    }
}

/// Run the agent of the space `placed`, or a workspace's shell without
/// one, in this caller as `attach` says.
pub async fn run(starting: &impl Starting, placed: Placed, attach: Attach) -> Result<i32> {
    match attach {
        Attach::Here => Box::pin(run_named(starting, placed, None)).await,
        Attach::Beside { focused } => Box::pin(run_beside(starting, placed, focused)).await,
    }
}

/// Run the agent of `placed` here once a workspace's preparation ends and
/// the queue lets it start, holding its entry meanwhile. It runs in the
/// place opened for it, named as `place_name` says, which its agent keeps
/// once it starts there. Without an agent, follow the preparation and
/// enter the workspace.
async fn run_named(
    starting: &impl Starting,
    placed: Placed,
    place_name: Option<PlaceName>,
) -> Result<i32> {
    let Placed {
        space,
        operation,
        entry,
        ..
    } = placed;
    let _hold = match &entry {
        Some(entry) => {
            Some(crate::client::queue::Hold::start(starting.caller().paths, &entry.id).await)
        }
        None => None,
    };
    let space = match (operation, space.to_workspace()) {
        (Some(operation), Some(workspace)) => {
            let agent = entry.as_ref().map(|entry| entry.agent.clone());
            match follow_preparation(starting, workspace.clone(), operation, agent).await? {
                Some(prepared) => Box::new(prepared.into()),
                None => {
                    return unprepared(starting, &workspace, entry.is_some()).await;
                }
            }
        }
        // An existing workspace opened without an agent, which the daemon
        // reopens as any start's, verifying its worktree first.
        (None, Some(_)) if entry.is_none() => {
            // The reopening names its workspace, so it reports nothing.
            starting.report_json((*space).clone().into())?;
            let plan = PlacePlan::new(&space.id, None);
            return Box::pin(execute_place(starting, plan)).await;
        }
        _ => space,
    };
    match entry {
        Some(entry) => start_held(starting, &space, &entry, place_name).await,
        None => {
            let workspace = (space.to_workspace()).context("a chat starts with its agent")?;
            shell_in(starting, &workspace).await
        }
    }
}

/// Run the agent of `placed`, or a workspace's shell without one, in a new
/// place beside this terminal, `focused` or in the background, where the
/// host under the space's settings opens one. That place follows a
/// workspace's preparation. Otherwise run it here.
async fn run_beside(starting: &impl Starting, placed: Placed, focused: bool) -> Result<i32> {
    let target = placed.settings_target();
    let settings = &crate::settings::of(starting.caller().paths, target).await?;
    let entry = placed.entry.as_deref();
    if let Some(entry) = entry
        && placed.operation.is_none()
        && !claimed(starting, &placed.space.name, entry).await?
    {
        return Ok(0);
    }
    let mut plan = PlacePlan {
        handoff: Some(PlaceHandoff {
            preparation: placed.operation.clone(),
        }),
        ..PlacePlan::new(&placed.space.id, entry.map(|entry| &entry.id))
    };
    let placement = match focused {
        true => Placement::Focus,
        false => Placement::Background,
    };
    let opened = hosting::start_place(
        starting.caller(),
        settings,
        placement,
        &mut plan,
        &placed.space,
    )
    .await;
    if !failing_entry(starting, entry, opened).await? {
        return run_named(starting, placed, None).await;
    }
    let shown = StartedBeside {
        space: placed.space.name.clone(),
        agent: entry.map(|entry| entry.agent.clone()),
    };
    starting.report_json(shown.into())?;
    Ok(0)
}

/// `opened`, after failing the starting launch `entry`, if any, with its
/// error, since no place runs its agent.
async fn failing_entry(
    starting: &impl Starting,
    entry: Option<&QueueEntry>,
    opened: Result<bool>,
) -> Result<bool> {
    if let (Some(entry), Err(error)) = (entry, &opened) {
        crate::queued_starts::fail(starting.caller().paths, &entry.id, error).await;
    }
    opened
}

/// Carry out `plan` in the place opened for it, or in no place. Follow the
/// preparation it hands over and run its agent once the queue lets it, as a
/// place beside a start's terminal does. Or run the agent of the starting
/// launch it names, or else give the workspace it names a shell.
pub async fn execute_place(starting: &impl Starting, plan: PlacePlan) -> Result<i32> {
    plan.report_running();
    if plan.handoff.is_some() {
        return Box::pin(run_in_place(starting, plan)).await;
    }
    if let Some(entry) = &plan.queue_entry {
        return Box::pin(run_entry(starting, entry, plan.place_name)).await;
    }
    shell_in_place(starting, &plan.space, plan.place_name).await
}

/// Give the workspace `space`, which its start's launch reopened, a shell
/// in the place opened for it, named as `place_name` says.
async fn shell_in_place(
    starting: &impl Starting,
    space: &SpaceId,
    place_name: Option<PlaceName>,
) -> Result<i32> {
    let records = crate::homes::records(starting.caller().paths, &SpaceSelector::id(space)).await?;
    let HomeRecords::Workspace(workspace) = &records else {
        anyhow::bail!("a chat starts with its agent");
    };
    super::run::host(starting, &records, place_name, None).await?;
    hosting::open_shell(starting.caller(), &workspace.path).await
}

/// Run the agent whose entry `plan` names, in the place opened for it, once
/// the preparation it follows ends and the queue lets it start. Without an
/// agent, give the workspace a shell.
async fn run_in_place(starting: &impl Starting, plan: PlacePlan) -> Result<i32> {
    let spaces = crate::client::spaces::list(starting.caller().paths, Question::Control).await?;
    let space = (spaces.find(&SpaceSelector::id(&plan.space)))
        .with_context(|| format!("no space {}", plan.space))?;
    let entry = match plan.queue_entry {
        Some(entry) => {
            let entries = crate::client::queue::entries(starting.caller().paths).await?;
            let entry = (entries.into_iter()).find(|queued| queued.id == entry);
            Some(entry.with_context(|| format!("the agent of {} left the queue", space.name))?)
        }
        None => None,
    };
    let placed = Placed {
        space: Box::new(space),
        operation: plan.handoff.and_then(|handoff| handoff.preparation),
        entry: entry.map(Box::new),
        // Its place is open already; nothing places it again.
        new_workspace: false,
    };
    run_named(starting, placed, plan.place_name).await
}

/// Start the agent of `entry`, which this process holds, here in `space`
/// once the queue lets it, else report it waiting there.
async fn start_held(
    starting: &impl Starting,
    space: &Space,
    entry: &QueueEntry,
    place_name: Option<PlaceName>,
) -> Result<i32> {
    if !claimed(starting, &space.name, entry).await? {
        return Ok(0);
    }
    starting.report_json(space.clone().into())?;
    Box::pin(run_entry(starting, &entry.id, place_name)).await
}

/// Claim the agent of `entry` for this process, reporting it waiting in
/// the space `name` when the queue does not let it start yet.
async fn claimed(starting: &impl Starting, name: &str, entry: &QueueEntry) -> Result<bool> {
    let claimed = crate::client::queue::claim(starting.caller().paths, &entry.id).await?;
    if claimed.state == QueueState::Queued {
        let text = output::queue::queued_in(Some(name), &claimed);
        starting.report(&text, claimed.into())?;
        return Ok(false);
    }
    Ok(true)
}

#[cfg(test)]
mod tests;
