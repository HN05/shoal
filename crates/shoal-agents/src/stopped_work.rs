use anyhow::{Context as _, Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
pub use shoal_protocol::executions::DiscardedAgent;

use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery::{LastSession, Saved, SavedExt as _};
use crate::model::Space;
use crate::protocol::SavedAgent;
use shoal_daemon_base::callers::Caller;
use shoal_protocol::saved::SavedSummary;
use shoal_protocol::space_names::SpaceSelector;

pub struct PermissionTargets<'a> {
    pub agents: &'a [SavedAgent],
    pub launches: &'a [SpaceSelector],
}

pub fn saves_work(state: &shoal_store::State, id: &shoal_ids::space_ids::SpaceId) -> bool {
    let entries = crate::saved_agents::rows::of_space(state, id);
    !Saved::of_entries(&entries).is_empty()
}

impl Agents {
    pub async fn saved_work(&self, daemon: &dyn Daemon, selector: &SpaceSelector) -> Result<Saved> {
        let space = daemon.spaces().space(selector).await?;
        self.saved(&space.id).await
    }

    /// One whose state cannot be read counts as saving nothing, so it costs
    /// only its own space.
    pub async fn saved_summaries(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Vec<SavedSummary>> {
        let spaces = daemon.scope().visible_spaces(caller).await?;
        let listed = crate::saved_agents::rows::by_space(&self.store.state());
        let summary = |space: Space| {
            let entries = listed.get(&space.id).map_or(&[][..], Vec::as_slice);
            let saved = Saved::of_entries(entries);
            (!saved.is_empty()).then(|| saved.summary(space.id))
        };
        Ok(spaces.into_iter().filter_map(summary).collect())
    }

    /// One a wrapper waits to restore stays, and one that cannot be kept, such
    /// as one a resume holds, stays stopped work.
    pub async fn keep_stopped_as_last_sessions(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?;
        self.release_abandoned_claims().await;
        let executions = self.space_executions(&space.id).await?;
        let mut saved = self.saved(&space.id).await?;
        saved.retain_unattended();
        let ended: Vec<ExecutionId> = (saved.agents.into_iter())
            .map(|agent| agent.id)
            .filter(|id| !executions.iter().any(|execution| execution.id == *id))
            .collect();
        (self.write_saved(daemon, move |tx| {
            let mut follow_ups = crate::follow_ups::FollowUps::default();
            for id in &ended {
                let (_, kept) = crate::saved_agents::rows::keep_as_last_session(tx, id)?;
                follow_ups = follow_ups.and(kept);
            }
            Ok(((), follow_ups))
        }))
        .await
    }

    pub async fn discard_stopped_agent(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<ExecutionId>,
    ) -> Result<DiscardedAgent> {
        let space = daemon.spaces().space(selector).await?;
        let mut saved = self.saved(&space.id).await?;
        if let Some(execution) = &execution {
            saved.retain_execution(execution);
        }
        ensure!(
            !saved.is_empty(),
            "no stopped agents or commands for this space"
        );
        let executions = self.forget_saved(daemon, &space, &saved, None).await?;
        Ok(DiscardedAgent {
            space: space.name.clone(),
            executions,
            launch: None,
        })
    }

    /// Discard what `shoal restore --discard-agent` discards of the space
    /// `selector` names: its stopped agents, last sessions and stopped
    /// commands, leaving an agent a wrapper waits to restore, and its failed
    /// launch; only the agent of `execution` when given.
    pub async fn discard_space_agent(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: Option<ExecutionId>,
    ) -> Result<DiscardedAgent> {
        let space = daemon.spaces().space(selector).await?;
        let mut saved = self.saved(&space.id).await?;
        saved.retain_unattended();
        let launch = match &execution {
            Some(execution) => {
                saved.retain_execution(execution);
                None
            }
            None => self.failed_launch_of(&space.id).await?,
        };
        let executions = match saved.is_empty() {
            true => Vec::new(),
            false => self.forget_saved(daemon, &space, &saved, None).await?,
        };
        if let Some(launch) = &launch {
            self.drop_failed_launch(&launch.id).await?;
        }
        Ok(DiscardedAgent {
            space: space.name.clone(),
            executions,
            launch,
        })
    }

    async fn forget_saved(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &Space,
        saved: &Saved,
        then: Option<LastSession>,
    ) -> Result<Vec<ExecutionId>> {
        self.release_abandoned_claims().await;
        let executions = self.space_executions(&space.id).await?;
        for agent in &saved.agents {
            ensure!(
                !executions.iter().any(|execution| execution.id == agent.id),
                "Shoal cannot confirm that agent {} stopped. Stop the agent or check its processes before continuing",
                agent.id
            );
        }
        let (id, ids) = (space.id.clone(), saved.execution_ids());
        (self.write_saved(daemon, move |tx| {
            use crate::saved_agents::rows;
            rows::refuse_claimed(&tx.state(), &ids)?;
            let mut follow_ups = rows::forget(tx, &id, &ids)?;
            if let Some(last) = then {
                let now = crate::time::UnixTime::now();
                follow_ups = follow_ups.and(rows::save_last_session(tx, &id, last, now)?);
            }
            Ok((ids, follow_ups))
        }))
        .await
    }

    /// Saves `taking` in the same transaction, so a failure discards nothing.
    pub(crate) async fn hand_over_stopped_agent(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        taking: LastSession,
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?;
        let saved = self.saved(&space.id).await?;
        self.forget_saved(daemon, &space, &saved, Some(taking))
            .await
            .map(drop)
    }

    pub async fn change_stopped_permissions(
        &self,
        daemon: &dyn Daemon,
        targets: PermissionTargets<'_>,
        change: &crate::config::permissions::PermissionChange,
        giver: &Caller,
    ) -> Result<()> {
        self.release_abandoned_claims().await;
        let mut changed = Vec::new();
        for agent in targets.agents {
            changed.push(self.changeable(daemon, agent, change, giver).await?);
        }
        let mut launches = Vec::new();
        for workspace in targets.launches {
            launches.push(
                self.changeable_launch(daemon, workspace, change, giver)
                    .await?,
            );
        }
        let agents: Vec<ExecutionId> = (changed.iter())
            .flat_map(|saved| saved.agent_ids().cloned().collect::<Vec<_>>())
            .collect();
        let (failed, waiting): (Vec<_>, Vec<_>) = (launches.into_iter())
            .map(|launch| (launch.state, launch.id, change.applied_to(launch.narrowing)))
            .partition(|(state, ..)| *state == crate::state::QueueState::Failed);
        let given = |launches: Vec<_>| (launches.into_iter()).map(|(_, id, given)| (id, given));
        let (waiting, failed) = (given(waiting).collect(), given(failed).collect());
        let change = change.clone();
        // Every target changes in one transaction, refusing them all when a
        // restore holds an agent or a launch started or went since.
        (self.write_saved(daemon, move |tx| {
            crate::saved_agents::rows::refuse_claimed(&tx.state(), &agents)?;
            crate::queue::setup_waits::give_launches(tx, waiting, failed)?;
            let mut follow_ups = crate::follow_ups::FollowUps::default();
            for execution in &agents {
                let changed = crate::saved_agents::rows::change_permission(tx, execution, &change)?;
                follow_ups = follow_ups.and(changed);
            }
            Ok(((), follow_ups))
        }))
        .await
    }

    async fn changeable_launch(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        change: &crate::config::permissions::PermissionChange,
        giver: &Caller,
    ) -> Result<crate::model::QueueEntry> {
        let space = daemon.spaces().space(selector).await?;
        let repository = space.repository_id().cloned();
        (daemon
            .permissions()
            .ensure_change_held(giver, &space, change, repository.as_ref()))
        .await?;
        if let Some(launch) = self.launch_awaiting_setup(&space.id).await? {
            return Ok(launch);
        }
        let failed = self.failed_launch_of(&space.id).await?;
        failed.with_context(|| {
            format!(
                "no agent in {} is waiting for setup or a retry after a failed start",
                space.name
            )
        })
    }

    /// A wrapper waiting to restore the agent restores it under the changed
    /// record.
    async fn changeable(
        &self,
        daemon: &dyn Daemon,
        agent: &SavedAgent,
        change: &crate::config::permissions::PermissionChange,
        giver: &Caller,
    ) -> Result<Saved> {
        let (space, execution) = (
            daemon.spaces().space(&agent.workspace).await?,
            &agent.execution,
        );
        let repository = space.repository_id().cloned();
        (daemon
            .permissions()
            .ensure_change_held(giver, &space, change, repository.as_ref()))
        .await?;
        let mut saved = self.saved(&space.id).await?;
        saved.retain_execution(execution);
        ensure!(
            !(saved.agents.is_empty() && saved.sessions.is_empty()),
            "{} has no stopped agent {execution}",
            space.name
        );
        Ok(saved)
    }
}

#[cfg(test)]
mod tests;
