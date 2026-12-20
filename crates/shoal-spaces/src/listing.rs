//! Listing spaces of both kinds: every space, or those at or below one,
//! each read in one transaction.
use crate::Spaces;
use crate::daemon::{Daemon, Records};
use anyhow::Result;
use shoal_daemon_base::callers::reach::{Need, Question};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;
use shoal_store::tree::{OwnAgents, TrackedAgents};
use std::path::Path;

use crate::{
    model::Space,
    {chats, scope::Caller, workspace},
};

impl Spaces {
    /// The workspaces by name, then the chats in start order.
    pub async fn present_spaces(&self, daemon: &dyn Daemon) -> Result<Vec<Space>> {
        self.spaces_within(daemon, None).await
    }

    /// Every space without `root`. The workspaces by name, then the chats in
    /// start order, then those of this machine below `root` through spaces
    /// on other machines.
    pub async fn spaces_within(
        &self,
        daemon: &dyn Daemon,
        root: Option<&SpaceId>,
    ) -> Result<Vec<Space>> {
        let mut spaces = self.local_spaces_within(root).await?;
        if let Some(root) = root {
            for below in daemon.hub().reached_through_elsewhere(root).await {
                spaces.extend(self.local_spaces_within(Some(&below)).await?);
            }
        }
        Ok(spaces)
    }

    /// Walks only through this machine's spaces.
    async fn local_spaces_within(&self, root: Option<&SpaceId>) -> Result<Vec<Space>> {
        let (root, owner) = (root.cloned(), self.root_dir_owner());
        let records = self.records.clone();
        (self.store)
            .read(move |tx| recorded_within(tx, &*records, &owner, root.as_ref()))
            .await
    }

    /// What reads this machine's spaces from the store's records, beside
    /// the store's thread.
    pub fn reader(&self) -> SpaceReader {
        SpaceReader {
            records: self.records.clone(),
            owner: self.root_dir_owner(),
        }
    }

    /// The built-in spaces, space 0 and the system space below it, while
    /// `caller` answers yes to `question` for every space and so for space 0
    /// too.
    pub(crate) async fn built_in_spaces_in_reach(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        question: Question,
    ) -> Result<Vec<Space>> {
        let need = Need::reading(question);
        let reach = (daemon.coordination())
            .reach(daemon.coordination_daemon(), caller, need)
            .await?;
        if !reach.every_space() {
            return Ok(Vec::new());
        }
        let (owner, records) = (self.root_dir_owner(), self.records.clone());
        let workdir = self.config.current().root_dir(&self.paths)?;
        (self.store)
            .read(move |db| chats::built_in_spaces(db, &*records, &owner, &workdir))
            .await
    }

    /// The spaces for which `caller` answers yes to `question`, with the
    /// turn state of the coordinator that does its work, the job the runner
    /// runs there, and what the processes of each workspace and job use.
    pub async fn listed_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        question: Question,
    ) -> Result<Vec<Space>> {
        let mut spaces = daemon.shown_spaces(caller, question).await?;
        self.load_coordinator_states(daemon, &mut spaces).await?;
        daemon.runner().attach_jobs(&mut spaces).await?;
        self.load_usage(&mut spaces);
        Ok(spaces)
    }

    /// From the latest sample, for each workspace and each space a job runs
    /// in.
    fn load_usage(&self, spaces: &mut [Space]) {
        let sampled = spaces
            .iter_mut()
            .filter(|space| space.worktree().is_some() || space.job.is_some());
        for space in sampled {
            space.usage = self.workspace_usage(&space.id);
        }
    }
}

/// What reads this machine's spaces as subscriptions and listings show
/// them, from the records a read holds.
#[derive(Clone)]
pub struct SpaceReader {
    records: std::sync::Arc<dyn Records>,
    owner: std::path::PathBuf,
}

impl SpaceReader {
    pub fn snapshot(&self) -> Self {
        Self {
            records: self.records.clone().for_view(),
            owner: self.owner.clone(),
        }
    }

    /// Every space `read` records, each with its agent.
    pub fn spaces(&self, read: &Read<'_>) -> Result<Vec<Space>> {
        recorded_within(read, &*self.records, &self.owner, None)
    }

    /// The space `id` as `read` records it, with its agent; none once it
    /// is gone.
    pub fn space(&self, read: &Read<'_>, id: &SpaceId) -> Result<Option<Space>> {
        let recorded =
            crate::spaces::selection::recorded_space(read, &*self.records, &self.owner, id)?;
        Ok(recorded.map(|(space, stored)| crate::spaces::sessions::with_agent(space, stored)))
    }

    /// The space `id` as [`Spaces::listed_spaces`] shows it, as `read`
    /// records it with `own` and `agents`: with its agent and, for a
    /// workspace, its coordinator's turn state; none once it is gone.
    pub fn listed(
        &self,
        read: &Read<'_>,
        id: &SpaceId,
        own: &OwnAgents,
        agents: &TrackedAgents,
    ) -> Result<Option<Space>> {
        let Some(mut space) = self.space(read, id)? else {
            return Ok(None);
        };
        self.load_coordinator_state(read, &mut space, own, agents)?;
        Ok(Some(space))
    }

    /// Every space as [`Self::listed`] shows it.
    pub fn every_listed(
        &self,
        read: &Read<'_>,
        own: &OwnAgents,
        agents: &TrackedAgents,
    ) -> Result<Vec<Space>> {
        let mut spaces = self.spaces(read)?;
        for space in &mut spaces {
            self.load_coordinator_state(read, space, own, agents)?;
        }
        Ok(spaces)
    }

    fn load_coordinator_state(
        &self,
        read: &Read<'_>,
        space: &mut Space,
        own: &OwnAgents,
        agents: &TrackedAgents,
    ) -> Result<()> {
        if space.worktree().is_some() {
            let records = &*self.records;
            space.coordinator_state =
                crate::coordinated::coordinator_state(read, records, &space.id, own, agents)?;
        }
        Ok(())
    }

    /// The sessions the agents of the space `id` reported, as `state`
    /// records them.
    pub fn sessions(
        &self,
        state: &shoal_store::State,
        id: &SpaceId,
    ) -> Result<Vec<shoal_protocol::transcripts::ReportedSession>> {
        crate::spaces::sessions::reported_sessions(state, &*self.records, id)
    }
}

/// The spaces at or below `root`, or every space, as `read` records them,
/// each with its agent: the workspaces by name, then the chats in start
/// order.
fn recorded_within(
    read: &Read<'_>,
    records: &dyn Records,
    owner: &Path,
    root: Option<&SpaceId>,
) -> Result<Vec<Space>> {
    let workspaces = workspace::workspaces_within(read, records, root)?;
    let mut recorded = (workspaces.into_iter())
        .map(|workspace| {
            let stored =
                crate::spaces::sessions::stored_agents(read.state(), records, &workspace.id)?;
            Ok((Space::from(workspace), stored))
        })
        .collect::<Result<Vec<_>>>()?;
    recorded.extend(chats::recorded_within(read, records, owner, root)?);
    Ok(crate::spaces::sessions::with_agents(recorded))
}
