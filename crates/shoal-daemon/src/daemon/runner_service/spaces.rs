//! The spaces the runner's jobs are for and run in, and the issues spaces
//! are assigned and wait for.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::containers::ContainerUsage;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_runner::daemon::{Assignments, Blockers, Spaces, Usage, WorkspaceSample};

use crate::{
    daemon::Manager,
    model::{Space, Workspace, WorkspaceUsage},
};

impl Spaces for Manager {
    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>> {
        Box::pin(self.spaces.present_spaces(self))
    }

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace_by_id(id))
    }

    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space_by_id(id))
    }

    fn select_space_id<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<SpaceId>> {
        Box::pin(async move { Ok(self.spaces.space(selector).await?.id) })
    }
}

impl Assignments for Manager {
    fn owned_issues(&self) -> BoxFuture<'_, Result<HashSet<ItemRef>>> {
        Box::pin(async move {
            let mut issues = self
                .store
                .read(|db| {
                    let done = shoal_spaces::spaces::done::done_spaces(db.state());
                    shoal_links::linked::issues_in_work(db, &done)
                })
                .await?;
            match shoal_links::daemon::Hub::other_machines(self).await {
                Ok(Some(directory)) => {
                    for listed in directory.spaces.iter().chain(&directory.pooled) {
                        issues.extend(listed.space.worked_issues().cloned());
                        issues.extend(listed.space.planning.iter().cloned());
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    crate::daemon::log!("cannot read issue ownership from the hub: {error:#}")
                }
            }
            Ok(issues)
        })
    }
}

impl Blockers for Manager {
    fn blocking_issues(&self) -> BoxFuture<'_, Result<HashMap<ItemRef, Vec<SpaceId>>>> {
        Box::pin(self.spaces.blocking_issues())
    }
}

impl Usage for Manager {
    fn workspace_usage(&self, id: &SpaceId) -> Option<WorkspaceUsage> {
        self.spaces.workspace_usage(id)
    }

    fn workspace_containers(&self, id: &SpaceId) -> Option<ContainerUsage> {
        self.spaces.workspace_containers(id)
    }

    fn workspace_sample(&self, id: &SpaceId) -> Option<WorkspaceSample> {
        let sample = self.spaces.workspace_sample(id)?;
        Some(WorkspaceSample {
            usage: sample.usage,
            programs: sample.programs,
            sampled_at: sample.sampled_at,
        })
    }
}
