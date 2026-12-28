use crate::Spaces;
use crate::daemon::Daemon;
use std::sync::Arc;

use anyhow::Result;
use shoal_protocol::{protocol::Started, space_names::SpaceSelector};

use super::{Preparing, home::Recorded, waiting::PreparationStart};
use crate::{
    model::{QueueAdmission, Space, Workspace},
    protocol::operations::{OperationSpec, Preparation},
    scope::Caller,
    state::WorkspaceState,
};

impl Spaces {
    pub(super) async fn prepare_space(
        &self,
        daemon: &Arc<dyn Daemon>,
        recorded: &Recorded,
        preparing: Preparing,
        admission: Option<&QueueAdmission>,
        caller: &Caller,
    ) -> Result<(Space, Started)> {
        let Ok(workspace) = recorded.space.clone().into_workspace() else {
            let space = self.space_by_id(&recorded.space.id).await?;
            let waiting = admission.map_or(0, |admission| admission.waiting);
            return Ok((space, Started::Queued { waiting }));
        };
        let may_wait = preparing.may_wait(&workspace)
            || self.waits_for_space(&workspace).await?
            || (workspace.checkout.is_pending()
                && crate::progress::current(&self.store.state(), &workspace.id)
                    .is_some_and(|progress| !progress.blockers.is_empty()));
        let Preparing {
            pr, waiting, env, ..
        } = preparing;
        let start = PreparationStart {
            steps: Preparation {
                setup: workspace.state == WorkspaceState::Preparing,
                // Its end lets an agent that awaits the preparation start.
                post_setup: recorded.awaits_preparation || !recorded.reused,
                pr,
                agent: None,
                waiting,
            },
            env,
            for_agent: admission.is_some_and(|admission| admission.entry.is_some()),
        };
        let (workspace, operation) =
            (self.begin_preparation(daemon, &workspace, start, may_wait, caller)).await?;
        if let Some(operation) = &operation {
            self.report_preparation_failure(daemon, (&workspace.id, None), operation);
        }
        let reused = recorded.reused;
        Ok((workspace.into(), Started::Preparing { operation, reused }))
    }

    async fn waits_for_space(&self, workspace: &Workspace) -> Result<bool> {
        let id = &workspace.id;
        Ok(self.pending_base_space(id).await?.is_some()
            || self.unready_copy_source(id).await?.is_some())
    }

    async fn begin_preparation(
        &self,
        daemon: &Arc<dyn Daemon>,
        workspace: &Workspace,
        start: PreparationStart,
        may_wait: bool,
        caller: &Caller,
    ) -> Result<(Workspace, Option<String>)> {
        let held = may_wait
            && self
                .hold_preparation(&**daemon, workspace, &start, caller)
                .await?;
        let recorded = self.workspace_by_id(&workspace.id).await?;
        if held {
            return Ok((recorded, None));
        }
        let spec = OperationSpec::Prepare {
            worktree: None,
            workspace: SpaceSelector::id(&workspace.id),
            steps: start.steps,
        };
        let starting = self.start_operation(daemon, spec, start.env, caller);
        let operation = starting.await?;
        Ok((recorded, Some(operation)))
    }
}
