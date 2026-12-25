use anyhow::{Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::space_names::SpaceSelector;

use super::pending::{Restart, ToDirectory};
use crate::Spaces;
use crate::daemon::Daemon;

impl Spaces {
    /// Moves `space` into `worktree`, which it has access to, or without one
    /// into its repository's checkout, once the turn of its running agent
    /// `execution` ends. The agent follows from a fork of its session.
    pub async fn change_directory(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        execution: ExecutionId,
        worktree: Option<WorktreeId>,
    ) -> Result<()> {
        let found = self.space(&SpaceSelector::id(space)).await?;
        self.ensure_not_converting(&found.id, &found.name).await?;
        ensure!(
            !self.space_removals.reserved(space),
            "{} is being removed",
            found.name
        );
        let state = self.store.state();
        let target = (worktree.as_ref()).map(|id| Target::in_state(&state, space, id));
        let working = found.worktree().map(|worktree| &worktree.id);
        checked_move(&found.name, working, target.as_ref())?;
        let id = space.clone();
        let follow_ups = (self.store)
            .write(move |tx| super::pending::record_directory_change(tx, &id, execution, worktree))
            .await?;
        self.follow_up(daemon, follow_ups).await
    }

    /// Runs once the agent's turn ended, with the hand-overs held. A
    /// worktree the space lost access to meanwhile refuses the move, which
    /// the relocation reports.
    pub(super) async fn move_directory(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        to: ToDirectory,
    ) -> Result<()> {
        let space = self.space(&SpaceSelector::id(id)).await?;
        let mode = (space.mode.clone()).unwrap_or_else(|| super::to_agent::default_mode(&space));
        let leaving = self.leaving_agent(id, &to.execution).await?;
        let origin = leaving.as_ref().and_then(|leaving| leaving.origin.clone());
        let saved = (self.save_forked(daemon, id, leaving, (mode, space.narrowing))).await?;
        let request = crate::stops::StopRequest::conversion();
        (daemon.stops().stop_space_agent_executions(id, &request)).await?;
        let restart = Restart {
            execution: saved.unwrap_or(to.execution),
            origin,
        };
        let (space, worktree) = (id.to_owned(), to.worktree);
        let follow_ups = (self.store)
            .write(move |tx| {
                super::record::moved_directory(tx, &space, worktree.as_ref(), &restart)
            })
            .await?;
        self.follow_up(daemon, follow_ups).await
    }
}

/// A worktree a space moves into, as `label` names it.
struct Target<'a> {
    worktree: &'a WorktreeId,
    label: String,
    accessed: bool,
    /// Another space that works in it.
    worker: Option<shoal_protocol::space_names::SpaceName>,
}

impl<'a> Target<'a> {
    fn in_state(state: &shoal_store::State, space: &SpaceId, worktree: &'a WorktreeId) -> Self {
        let worker = shoal_store::spaces::working_in(state, worktree)
            .find(|row| row.id != *space)
            .map(|row| row.record.name.clone());
        Self {
            worktree,
            label: crate::accesses::records::label(state, worktree),
            accessed: crate::accesses::records::access(state, space, worktree).is_some(),
            worker,
        }
    }
}

/// Refuses a move into the directory the space `name` works in already,
/// into a worktree it has no access to, or into one another space works in,
/// since a worktree's removal moves only one worker out (#6543). Without a
/// target, the space moves into its repository's checkout.
fn checked_move(name: &str, working: Option<&WorktreeId>, to: Option<&Target<'_>>) -> Result<()> {
    let Some(to) = to else {
        ensure!(
            working.is_some(),
            "{name} works in its repository's checkout already"
        );
        return Ok(());
    };
    let label = &to.label;
    ensure!(
        working != Some(to.worktree),
        "{name} works in {label} already"
    );
    ensure!(
        to.accessed,
        "{name} has no access to {label}; run `shoal worktree read` or `write` first"
    );
    if let Some(worker) = &to.worker {
        anyhow::bail!(
            "{worker} works in {label}, and a worktree has one space working in it; {name} reads it from where it works"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
