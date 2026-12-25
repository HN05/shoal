use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use shoal_protocol::removal::WorktreeRelease;

use super::decide::{Effect, Event};
use super::pending::{Restart, ToDirectory};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::Space;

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
        let found = self.movable_space(space).await?;
        let state = self.store.state();
        let target = (worktree.as_ref()).map(|id| Target::in_state(&state, space, id));
        let working = found.worktree().map(|worktree| &worktree.id);
        checked_move(&found.name, working, target.as_ref())?;
        let (id, to) = (space.clone(), ToDirectory::new(execution, worktree));
        let follow_ups = (self.store)
            .write(move |tx| super::pending::record_directory_change(tx, &id, to))
            .await?;
        self.follow_up(daemon, follow_ups).await
    }

    /// Moves `space` out of `worktree`, where it works, into its
    /// repository's checkout and releases the worktree.
    pub(crate) async fn move_out_of(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        worktree: &WorktreeId,
    ) -> Result<WorktreeRelease> {
        let to = ToDirectory {
            releasing: Some(worktree.clone()),
            ..ToDirectory::new(ExecutionId::generate(), None)
        };
        Ok(match self.move_space_to(daemon, space, to).await? {
            Moved::AfterTurn => WorktreeRelease::MovesOut,
            Moved::Now { released } => released.unwrap_or(WorktreeRelease::Kept),
        })
    }

    /// Moves `space` as `to` says once its running agent's turn ends, else
    /// at once from its saved session, with its agent kept stopped. The
    /// agent's execution replaces the one `to` names.
    pub(crate) async fn move_space_to(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        to: ToDirectory,
    ) -> Result<Moved> {
        let found = self.movable_space(space).await?;
        let admissions = self.claims.agent_admission(space).await?;
        let id = space.clone();
        if let Some(execution) = self.running_agent(daemon, space).await? {
            let to = ToDirectory { execution, ..to };
            let follow_ups = (self.store)
                .write(move |tx| super::pending::record_directory_change(tx, &id, to))
                .await?;
            drop(admissions);
            self.follow_up(daemon, follow_ups).await?;
            return Ok(Moved::AfterTurn);
        }
        daemon.agents().ensure_replaceable(&found).await?;
        let saved = crate::spaces::sessions::newest_saved(&self.saved_entries(space).await?);
        let to = ToDirectory {
            execution: (saved.map(|saved| saved.execution)).unwrap_or(to.execution),
            held: true,
            ..to
        };
        let claim = self
            .begin_stopped_move(space, &found.name, to.clone())
            .await?;
        drop(admissions);
        let moved = async {
            self.move_directory(daemon, space, to.clone()).await?;
            self.restart_handed_over(daemon, space).await
        }
        .await;
        if moved.is_err() {
            let id = space.clone();
            (self.store)
                .write(move |tx| super::pending::forget(tx, &id))
                .await?;
        }
        claim.release().await?;
        moved?;
        let released = self.release_left(daemon, space, &to).await?;
        Ok(Moved::Now { released })
    }

    /// Records the move and claims its step in one transaction, so that no
    /// relocation pass carries the move out beside this one.
    async fn begin_stopped_move(
        &self,
        space: &SpaceId,
        name: &SpaceName,
        to: ToDirectory,
    ) -> Result<Claim> {
        let id = space.clone();
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [space.as_str()]);
        let begun = (self.claims)
            .try_take_recorded(wanted, move |tx, claim| {
                super::pending::record_stopped_directory_change(tx, &id, to)?;
                let begin = (&Event::Proceed, Effect::HandOver);
                super::pending::begin_step(tx, &id, begin, claim)
            })
            .await?;
        let (claim, _) = begun.with_context(|| format!("{name} is changing already"))?;
        Ok(claim)
    }

    async fn movable_space(&self, space: &SpaceId) -> Result<Space> {
        let found = self.space(&SpaceSelector::id(space)).await?;
        self.ensure_not_converting(&found.id, &found.name).await?;
        ensure!(
            !self.space_removals.reserved(space),
            "{} is being removed",
            found.name
        );
        Ok(found)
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
        let mode = (to.mode.clone()).or(space.mode.clone());
        let mode = mode.unwrap_or_else(|| super::to_agent::default_mode(&space));
        let leaving = self.leaving_agent(id, &to.execution).await?;
        let origin = leaving.as_ref().and_then(|leaving| leaving.origin.clone());
        let saved = (self.save_forked(daemon, id, leaving, (mode, space.narrowing))).await?;
        let request = crate::stops::StopRequest::conversion();
        (daemon.stops().stop_space_agent_executions(id, &request)).await?;
        let restart = Restart {
            execution: saved.unwrap_or(to.execution.clone()),
            origin,
        };
        let space = id.to_owned();
        let follow_ups = (self.store)
            .write(move |tx| super::record::moved_directory(tx, &space, &to, &restart))
            .await?;
        self.follow_up(daemon, follow_ups).await
    }

    /// Releases the worktree the move `to` left once the move ended, when
    /// the space was the last to keep it, so that it goes for every space.
    pub(super) async fn release_left(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        to: &ToDirectory,
    ) -> Result<Option<WorktreeRelease>> {
        let Some(left) = &to.releasing else {
            return Ok(None);
        };
        if crate::accesses::records::access(&self.store.state(), id, left).is_none() {
            return Ok(Some(WorktreeRelease::Kept));
        }
        // Boxed, since a release of the worktree a space works in moves it out
        // first, which calls this.
        let released = Box::pin(self.release_worktree(daemon, id, left)).await?;
        Ok(Some(released))
    }
}

/// When a relocation moves its space.
pub(crate) enum Moved {
    AfterTurn,
    /// With what the release of the worktree it left did, if it released one.
    Now {
        released: Option<WorktreeRelease>,
    },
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
