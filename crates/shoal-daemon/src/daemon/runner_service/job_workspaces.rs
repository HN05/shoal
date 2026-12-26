//! What the runner's claims need of the daemon's workspaces and leases.

use crate::daemon::scope::Caller;
use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{resources::ResourceRequest, space_names::SpaceSelector};
use shoal_refs::CommitId;
use shoal_runner::daemon::{Leases, RecordClaim, RecordedJobWorkspace, Workspaces};
use std::{collections::BTreeMap, path::PathBuf};

use crate::{
    daemon::{Manager, allocation::Allocation, workspace::commits},
    model::Workspace,
    removal::{InspectionPolicy, UnsavedWork},
};

impl Workspaces for Manager {
    fn move_job_workspace<'a>(
        &'a self,
        id: &'a SpaceId,
        commit: &'a CommitId,
        reference: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.move_job_workspace(self, id, commit, reference))
    }

    fn workspace_environment<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<BTreeMap<String, String>>> {
        Box::pin(async move {
            let selector = SpaceSelector::id(id);
            self.spaces.space_environment(self, &selector).await
        })
    }

    fn workspace_directories<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<PathBuf>>> {
        Box::pin(self.spaces.workspace_directories(self, id))
    }

    fn remove_claimed_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let selector = SpaceSelector::id(id);
            (self.spaces.remove_selected(
                self,
                &selector,
                UnsavedWork::All,
                InspectionPolicy::GitOnly,
            ))
            .await?;
            Ok(())
        })
    }

    fn return_job_workspace<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.return_job_workspace(self, id))
    }

    fn record_job_workspace<'a>(
        &'a self,
        space: &'a SpaceId,
        repository: &'a RepositoryId,
        directory: &'a str,
        at: (&'a CommitId, Option<&'a str>),
        claim: RecordClaim,
    ) -> BoxFuture<'a, Result<Box<dyn RecordedJobWorkspace<'a> + 'a>>> {
        Box::pin(async move {
            let recorded = (self
                .spaces
                .record_job_workspace(self, space, repository, directory, at, claim))
            .await?;
            let recorded: Box<dyn RecordedJobWorkspace<'a> + 'a> = Box::new(Recorded {
                manager: self,
                recorded,
            });
            Ok(recorded)
        })
    }
}

impl Leases for Manager {
    fn hold_permit<'a>(
        &'a self,
        id: &'a SpaceId,
        pool: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let request = ResourceRequest {
                mode: None,
                kind: None,
                pool: pool.to_owned(),
                name: name.into(),
                resource: None,
                reason: None,
                queue: false,
            };
            let selector = SpaceSelector::id(id);
            match (self
                .leases
                .acquire_resource(self, &selector, request, Caller::root()))
            .await?
            {
                Allocation::Granted(_) => Ok(true),
                Allocation::Busy(_) => Ok(false),
                Allocation::Approval(_) => {
                    bail!("the {pool} pool needs approval, which a CI job cannot ask for")
                }
            }
        })
    }
}

/// A job workspace recorded and not yet checked out.
struct Recorded<'a> {
    manager: &'a Manager,
    recorded: commits::RecordedJobWorkspace,
}

impl<'a> RecordedJobWorkspace<'a> for Recorded<'a> {
    fn id(&self) -> &SpaceId {
        self.recorded.id()
    }

    fn check_out(self: Box<Self>) -> BoxFuture<'a, Result<Workspace>> {
        let Recorded { manager, recorded } = *self;
        Box::pin(manager.spaces.check_out_job_workspace(manager, recorded))
    }
}
