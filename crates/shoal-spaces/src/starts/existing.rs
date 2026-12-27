//! A new space that works in a worktree that exists already: on this
//! machine, or in this machine's replica of one whose home is elsewhere.
use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::model::{
    Access, AskedAccess, AskedReplica, ReplicaSnapshot, SentReplica, WorktreeHold, WorktreeSelector,
};
use shoal_protocol::space_names::SpaceName;
use shoal_store::State;

use super::{NewSpace, Recorded};
use crate::accesses::records as accesses;
use crate::replicas::{Answered, Whereabouts};
use crate::scope::Caller;
use crate::start_plan::Planned;
use crate::state::WorkspaceState;
use crate::{Spaces, config::Effective, daemon::Daemon, protocol::operations::QueuedLaunch};

impl Spaces {
    /// Refuses a worktree here that the caller may not write, that is not
    /// ready or that another space works in. The home of one elsewhere
    /// decides once the start asks for it.
    pub(crate) async fn check_writes(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &WorktreeSelector,
    ) -> Result<()> {
        (self.check_home_access(daemon, caller, selector, Access::Write)).await?;
        let found = self.locate_worktree(daemon, selector).await?;
        let state = self.store.state();
        match shoal_store::spaces::worktree_row(&state, found.worktree()) {
            Some(_) => ensure_takes_worker(&state, found.worktree()),
            None => Ok(()),
        }
    }

    pub(super) async fn record_in_existing(
        &self,
        daemon: &dyn Daemon,
        selector: &WorktreeSelector,
        new: NewSpace,
        agent: Option<&QueuedLaunch>,
        caller: &Caller,
    ) -> Result<Recorded> {
        self.check_writes(daemon, caller, selector).await?;
        let found = self.locate_worktree(daemon, selector).await?;
        if let Whereabouts::Elsewhere(elsewhere) = &found
            && !(self.reaches_replica(daemon, caller, elsewhere, Question::Control)).await?
        {
            let home = crate::replicas::joined_machine(daemon, &elsewhere.home).await?;
            let asked = AskedReplica::OfWorktree {
                worktree: elsewhere.worktree.clone(),
                access: AskedAccess::Exactly {
                    access: Access::Write,
                    hold: true,
                },
            };
            let answered = self.ask_home(daemon, &home, asked, caller).await?;
            if let Some(snapshot) = &answered.sent.snapshot {
                return self
                    .record_with_replica(daemon, (&answered, snapshot), new, agent)
                    .await;
            }
        }
        self.record_worker(daemon, found.worktree(), new, agent)
            .await
    }

    async fn record_worker(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        mut new: NewSpace,
        agent: Option<&QueuedLaunch>,
    ) -> Result<Recorded> {
        let state = self.store.state();
        ensure_takes_worker(&state, worktree)?;
        let row = shoal_store::spaces::worktree_row(&state, worktree)
            .context("the worktree went meanwhile")?;
        let directory = row.path.file_name().unwrap_or_default().to_string_lossy();
        new.name
            .get_or_insert_with(|| SpaceName::derive(&directory, "workspace"));
        let home = (
            Some(row.repository_id.clone()),
            Planned::Opens(worktree.clone()),
        );
        let space = self.record_new_space(daemon, home, new, agent);
        self.recorded_worker(&space.await?.id, true).await
    }

    /// The space is recorded before the replica, whose access names it. The
    /// start's own preparation makes the replica and sets it up.
    async fn record_with_replica(
        &self,
        daemon: &dyn Daemon,
        (answered, snapshot): (&Answered, &ReplicaSnapshot),
        mut new: NewSpace,
        agent: Option<&QueuedLaunch>,
    ) -> Result<Recorded> {
        let repository = (daemon.repositories())
            .register_repository(snapshot.origin.clone().into(), None, None)
            .await?;
        new.name.get_or_insert_with(|| snapshot.name.clone());
        let home = (Some(repository.id), Planned::NONE);
        let space = self.record_new_space(daemon, home, new, agent);
        let space = match space.await {
            Ok(space) => space.id,
            Err(error) => {
                let carried = (snapshot.origin.as_str(), &snapshot.files);
                self.release_carried_hold(daemon, carried).await;
                return Err(error);
            }
        };
        if let Err(error) = self
            .work_in_replica(daemon, &space, answered, snapshot)
            .await
        {
            (self.forget_failed_start(&space, format!("{error:#}"))).await?;
            return Err(error);
        }
        self.recorded_worker(&space, false).await
    }

    async fn work_in_replica(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        Answered { home, sent, .. }: &Answered,
        snapshot: &ReplicaSnapshot,
    ) -> Result<()> {
        let SentReplica {
            worktree, access, ..
        } = sent;
        let hold = Some(WorktreeHold::default());
        self.record_replica(daemon, space, hold, (home, worktree, *access), snapshot)
            .await?;
        let (space, worktree) = (space.clone(), worktree.clone());
        (self.store)
            .write(move |tx| {
                crate::spaces::records::work_in(tx, &space, Some(&worktree));
                Ok(())
            })
            .await
    }

    async fn recorded_worker(&self, space: &SpaceId, reused: bool) -> Result<Recorded> {
        Ok(Recorded {
            space: self.space_by_id(space).await?,
            new_space: true,
            reused,
            awaits_preparation: !reused,
        })
    }

    /// The settings a ready worktree here has; none for one that is still to
    /// come here, whose repository's apply.
    pub(super) async fn existing_settings(
        &self,
        daemon: &dyn Daemon,
        selector: &WorktreeSelector,
    ) -> Result<Option<Effective>> {
        let Ok(found) = self.selected_worktree(selector) else {
            return Ok(None);
        };
        let workspace = self.readable_by_id(daemon, &found.id).await?;
        (daemon.settings())
            .workspace_settings_with_templates(&workspace)
            .await
            .map(Some)
    }
}

fn ensure_takes_worker(state: &State, worktree: &WorktreeId) -> Result<()> {
    let label = accesses::label(state, worktree);
    let row = shoal_store::spaces::worktree_row(state, worktree)
        .with_context(|| format!("{label} went meanwhile"))?;
    ensure!(
        row.state == WorkspaceState::Ready,
        "{label} is {}, and a space starts only in a ready worktree",
        row.state
    );
    if let Some(worker) = shoal_store::spaces::working_in(state, worktree).next() {
        let worker = shoal_store::spaces::shown(state, &worker.id);
        anyhow::bail!(
            "space {worker} works in {label}, and a worktree has one space working in it; read it with --read"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
