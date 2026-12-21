use shoal_selectors::Selector;
use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use shoal_core::transfer::CarriedRecord;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::model::AgentResume;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transfer::StoppedExecutions;

use crate::{
    caller::Caller,
    client::{connection::CommandPaths, output::restore::Reopened},
    model::{Located, RemovedSpace, RestoredSpace, Space},
    preparation::{self, Frontend},
    resume::Resuming,
    state::WorkspaceState,
};

pub trait Reopening: Frontend {
    fn resuming(&self) -> impl Resuming + '_;

    fn carried(&self, reopened: &Reopened);
}

/// Refuses a space whose preparation did not finish, naming the command that
/// retries it.
pub async fn prepare_set_up(
    caller: Caller<'_>,
    reopening: &impl Reopening,
    restored: RestoredSpace,
) -> Result<Reopened> {
    let (name, number) = (restored.space.name.clone(), restored.space.number);
    (prepare_restored(caller, reopening, restored).await?).with_context(|| {
        format!(
            "the preparation of {name} did not finish; shoal setup {number} retries it",
            number = Selector::from(number)
        )
    })
}

/// `None` when its worktree or setup did not finish.
pub async fn prepare_restored(
    caller: Caller<'_>,
    reopening: &impl Reopening,
    restored: RestoredSpace,
) -> Result<Option<Reopened>> {
    for warning in &restored.warnings {
        eprintln!("warning: {warning}");
    }
    if restored.machine.is_none() {
        prepare_sessions(caller, &restored).await;
    }
    let RestoredSpace {
        machine,
        space,
        removed,
        warnings,
        ..
    } = restored;
    let Some(space) = prepare_worktree(caller, reopening, space).await? else {
        return Ok(None);
    };
    if machine.is_none() {
        set_up_held_worktrees(caller.paths, reopening, &removed).await;
    }
    let space = link_prs(caller.paths, space, &removed).await?;
    // Its worktree failed, as a warning said; its preparation retries it.
    if (space.worktree()).is_some_and(|worktree| worktree.checkout.is_pending()) {
        return Ok(None);
    }
    Ok(Some(Reopened {
        machine,
        agents_saved: saves_agents(&removed),
        space,
        removed,
        warnings,
        queued: None,
    }))
}

/// A space without a worktree has none.
pub async fn run_post_setup(
    paths: &CommandPaths,
    reopening: &impl Reopening,
    reopened: &Reopened,
) -> Result<()> {
    match reopened.space.to_workspace() {
        Some(workspace) => preparation::run_post_setup(paths, reopening, &workspace).await,
        None => Ok(()),
    }
}

pub async fn place_sessions(caller: Caller<'_>) -> Result<i32> {
    let restored = serde_json::from_reader(std::io::stdin().lock())?;
    prepare_sessions(caller, &restored).await;
    Ok(0)
}

async fn prepare_sessions(caller: Caller<'_>, restored: &RestoredSpace) {
    let space = &restored.space;
    let removed = &restored.removed;
    crate::launch::install_kept_session_files(caller, space, removed, &restored.session_files)
        .await;
    if let Some(workspace) = space.to_workspace() {
        crate::launch::trust_resumed(caller, &workspace, removed).await;
    }
}

async fn prepare_worktree(
    caller: Caller<'_>,
    reopening: &impl Reopening,
    space: Space,
) -> Result<Option<Space>> {
    let workspace = match space.into_workspace() {
        Ok(workspace) => workspace,
        Err(space) => return Ok(Some(space)),
    };
    if workspace.state != WorkspaceState::Preparing {
        return Ok(Some(Space::from(workspace)));
    }
    let set_up = preparation::setup_workspace(caller.paths, reopening, &workspace, false).await?;
    Ok(set_up.map(|set_up| Space::from(set_up.workspace)))
}

/// Warns of each that did not open or set up, since the space is back either
/// way.
async fn set_up_held_worktrees(
    paths: &CommandPaths,
    reopening: &impl Reopening,
    removed: &RemovedSpace,
) {
    for id in &removed.held_worktrees {
        let selector = shoal_protocol::model::WorktreeSelector::Id(id.clone());
        let set_up = preparation::setup_worktree(paths, reopening, selector, None, true);
        if let Err(error) = set_up.await {
            eprintln!("warning: a worktree it held is not set up: {error:#}");
        }
    }
}

/// Warns of each PR that does not link.
async fn link_prs(paths: &CommandPaths, space: Space, removed: &RemovedSpace) -> Result<Space> {
    let mut linked = false;
    for pr in &removed.links.prs {
        let url = pr.url.clone().into();
        linked |= crate::opened_pull::link_or_warn(paths, &space.id, &url, pr.title.clone()).await;
    }
    if !linked {
        return Ok(space);
    }
    match crate::client::spaces::locate(paths, SpaceSelector::id(&space.id)).await? {
        Located::Here(linked) => Ok(*linked),
        Located::Elsewhere { .. } => Ok(space),
    }
}

/// Warns when that fails, since `shoal resume` still resumes them.
pub async fn queue_agents(caller: Caller<'_>, reopening: &impl Reopening, reopened: &mut Reopened) {
    match resumed(&reopened.removed) {
        Resumed::SavedAgents => queue_restores(caller, reopening, reopened).await,
        Resumed::CarriedLaunch => queue_carried_launch(caller, reopening, reopened).await,
        Resumed::Nothing => {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resumed {
    SavedAgents,
    /// A new agent, which takes the place of the space's older sessions.
    CarriedLaunch,
    /// The launch its record kept stays failed until `shoal resume`, and its
    /// older sessions stay behind it.
    Nothing,
}

/// The launch it kept, when it kept one, unless that stays failed, else its
/// saved agents.
fn resumed(removed: &RemovedSpace) -> Resumed {
    match &removed.launch {
        Some(kept) if kept.failed.is_some() => Resumed::Nothing,
        Some(_) => Resumed::CarriedLaunch,
        None => Resumed::SavedAgents,
    }
}

/// A failure is told as `reopening` tells one, and `shoal resume` still queues
/// it.
async fn queue_carried_launch(
    caller: Caller<'_>,
    reopening: &impl Reopening,
    reopened: &mut Reopened,
) {
    let resume = AgentResume {
        env: crate::terminal::start_environment(caller.env),
        ..AgentResume::default()
    };
    let mut report = reopened.queued.take().unwrap_or_default();
    let resuming = reopening.resuming();
    let space = &reopened.space;
    crate::resume::stopped::resume_one(caller.paths, space, resume, &resuming, &mut report).await;
    reopened.queued = Some(report);
}

async fn queue_restores(caller: Caller<'_>, reopening: &impl Reopening, reopened: &mut Reopened) {
    let executions = saved_executions(&reopened.removed);
    if executions.is_empty() {
        return;
    }
    let stopped = StoppedExecutions::from([(reopened.space.id.clone(), executions)]);
    let resuming = reopening.resuming();
    match crate::resume::stopped::restore(caller, &stopped, &resuming).await {
        Ok(queued) => {
            reopened.queued = Some(queued);
            reopened.agents_saved = false;
        }
        Err(error) => eprintln!(
            "warning: cannot queue the stopped agents; shoal resume {} resumes them: {error:#}",
            Selector::from(reopened.space.number)
        ),
    }
}

/// A stopped one, a last session, or the launch of one that had yet to start.
pub fn saves_agents(removed: &RemovedSpace) -> bool {
    !(removed.agents.is_empty() && removed.last_sessions.is_empty()) || removed.launch.is_some()
}

pub fn saved_executions(removed: &RemovedSpace) -> BTreeSet<ExecutionId> {
    let agents = removed.agents.iter().map(|agent| &agent.execution);
    let last = removed.last_sessions.iter().map(|last| &last.execution);
    agents.chain(last).cloned().collect()
}

/// Parents first. A space that did not open keeps its record, when the import
/// made one, for `shoal restore`.
pub async fn open_carried(
    caller: Caller<'_>,
    reopening: &impl Reopening,
    carried: Vec<CarriedRecord>,
    restore: bool,
) -> Vec<anyhow::Error> {
    let mut failed = Vec::new();
    for record in carried {
        match record {
            CarriedRecord::Recorded { name, space } => {
                if let Err(error) = open_one(caller, reopening, &space, restore).await {
                    let retry = format!("cannot open {name} again; shoal restore {space} retries");
                    failed.push(error.context(retry));
                }
            }
            CarriedRecord::Failed { name, error } => {
                failed.push(anyhow::anyhow!("cannot open {name} again: {error}"));
            }
        }
    }
    failed
}

/// Refusing lets a move keep what did not arrive.
pub fn ensure_carried_opened(failed: Vec<anyhow::Error>) -> Result<()> {
    if failed.is_empty() {
        return Ok(());
    }
    let failures: Vec<String> = failed.iter().map(|error| format!("{error:#}")).collect();
    anyhow::bail!(
        "the space opened, but not every space it carries:\n  {}",
        failures.join("\n  ")
    )
}

async fn open_one(
    caller: Caller<'_>,
    reopening: &impl Reopening,
    id: &SpaceId,
    restore: bool,
) -> Result<()> {
    let paths = caller.paths;
    let restored = crate::client::removal::restore(paths, SpaceSelector::id(id), None).await?;
    let mut reopened = prepare_set_up(caller, reopening, restored).await?;
    let post_setup = run_post_setup(paths, reopening, &reopened).await;
    if post_setup.is_ok() && restore {
        queue_agents(caller, reopening, &mut reopened).await;
    }
    reopening.carried(&reopened);
    post_setup.context("it opened, but its hooks.post_setup failed")
}

#[cfg(test)]
mod tests;
