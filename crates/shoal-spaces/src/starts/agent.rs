//! The caller may not give the agent what its own space does not hold.
use crate::Spaces;
use crate::daemon::Daemon;
use shoal_daemon_base::blockers::WorkerBlockers;
use shoal_protocol::links::issue::Claim;
use std::collections::BTreeMap;

use anyhow::Result;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::space_names::SpaceSelector;

use super::{StartIssue, home::Home};
use crate::{
    agent::Agent,
    agents::{check_queued_launch, resolve_launch},
    config::{Effective, modes::ModeName},
    forge::items::reference::ItemInput,
    model::{Space, Workspace},
    protocol::operations::{LaunchIssue, LaunchRequest, QueuedLaunch},
    scope::Caller,
};

pub struct Preparing<L = QueuedLaunch> {
    pub issue: Option<ItemInput>,
    pub claim: Claim,
    pub pr: Option<ItemInput>,
    pub agent: Option<Box<L>>,
    pub waiting: Option<Box<QueuedLaunch>>,
    pub queue_entry: Option<QueueEntryId>,
    /// The preparation waits for these too before it creates a new worktree.
    pub blockers: WorkerBlockers,
    /// Nothing follows the preparation, which then also waits before it creates
    /// a new worktree while disk protection holds back new starts.
    pub unfollowed: bool,
    pub env: Option<BTreeMap<String, String>>,
}

impl Preparing<LaunchRequest> {
    /// Resolve the agent it asks for below a space that runs `parent`.
    pub(crate) async fn resolved(
        self,
        parent: Option<&Agent>,
        inherited: &shoal_core::env::Environment,
        settings: impl AsyncFnOnce() -> Result<Effective>,
    ) -> Result<Preparing> {
        let Self {
            issue,
            claim,
            pr,
            agent,
            waiting,
            queue_entry,
            blockers,
            unfollowed,
            env,
        } = self;
        let agent = match (agent, &waiting) {
            (None, None) => None,
            (agent, waiting) => {
                let settings = settings().await?;
                let launcher = crate::terminal::launcher_program(&settings, inherited);
                if let Some(waiting) = waiting {
                    check_queued_launch(waiting, (&settings, launcher))?;
                }
                let resolved =
                    agent.map(|agent| resolve_launch(*agent, parent, (&settings, launcher)));
                resolved.transpose()?.map(Box::new)
            }
        };
        Ok(Preparing {
            issue,
            claim,
            pr,
            agent,
            waiting,
            queue_entry,
            blockers,
            unfollowed,
            env,
        })
    }
}

impl Preparing {
    /// Admission already gave the agent its slot, and its caller authorized the
    /// start before.
    fn admit_at_once(&mut self) {
        if let Some(agent) = &mut self.agent {
            agent.now = true;
        }
    }

    /// The claim of a pooled space held a slot for it from its bid. One that
    /// its blockers hold again waits for them, as any launch does.
    pub fn admit_claimed(&mut self) {
        if self.blockers.is_empty() {
            self.admit_at_once();
        }
    }

    pub(super) fn may_wait(&self, workspace: &Workspace) -> bool {
        workspace.checkout.is_pending() && (!self.blockers.is_empty() || self.unfollowed)
    }

    pub(super) fn work_on(&mut self, issue: Option<&StartIssue>) {
        if let (Some(agent), Some(issue)) = (&mut self.agent, issue) {
            agent.issue.get_or_insert_with(|| LaunchIssue::from(issue));
        }
    }

    pub(super) fn mode(&self) -> Option<ModeName> {
        let agent = self.agent.as_ref()?;
        Some((agent.mode.clone()).unwrap_or(ModeName::DEFAULT))
    }
}

impl Spaces {
    pub(super) async fn resolve_start_agent(
        &self,
        daemon: &dyn Daemon,
        home: &Home<'_>,
        parent: &shoal_ids::space_ids::SpaceId,
        preparing: Preparing<LaunchRequest>,
    ) -> Result<Preparing> {
        let above = self.agent_of_parent(parent).await?;
        (preparing.resolved(above.as_ref(), self.config.inherited(), async || {
            self.home_settings(daemon, home, parent).await
        }))
        .await
    }

    pub(super) async fn authorize_start_agent(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        preparing: &Preparing,
        repository: Option<&RepositoryId>,
    ) -> Result<()> {
        let Some(agent) = &preparing.agent else {
            return Ok(());
        };
        let (giver, given) = (caller, &agent.narrowing);
        (daemon.coordination().ensure_caller_holds(
            daemon.coordination_daemon(),
            giver,
            given,
            repository,
        ))
        .await?;
        if !agent.now {
            return Ok(());
        }
        let start = "start the agent of a new space now".to_owned();
        (daemon.coordination().authorize_ahead_of_queue(
            daemon.coordination_daemon(),
            caller,
            start,
            repository.cloned(),
        ))
        .await
    }

    pub(super) async fn ensure_start_agent_held(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        preparing: &Preparing,
        caller: &Caller,
    ) -> Result<()> {
        let (Some(agent), Some(mode)) = (&preparing.agent, preparing.mode()) else {
            return Ok(());
        };
        let (giver, space) = (caller, SpaceSelector::id(&space.id));
        (daemon.coordination().ensure_agent_held(
            daemon.coordination_daemon(),
            giver,
            &space,
            &mode,
            &agent.narrowing,
        ))
        .await
    }
}

#[cfg(test)]
mod tests;
