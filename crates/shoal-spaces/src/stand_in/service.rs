use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_coordination::daemon::Attaching;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::files::{FileSource, NewFile};
use shoal_protocol::model::{Located, Space, Workspace};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::tree::{OwnAgents, TrackedAgents};

use super::StandIn;
use crate::alerts::NewAlert;
use crate::scope::Caller;

impl shoal_coordination::daemon::Spaces for StandIn {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space(selector))
    }

    fn select_space_id<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<SpaceId>> {
        Box::pin(self.spaces.select_space_id(selector))
    }

    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space_by_id(id))
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        Box::pin(self.spaces.find_space(id))
    }

    fn space_anywhere<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Located>> {
        Box::pin(self.spaces.space_anywhere(self, selector))
    }

    fn space_with_task_anywhere<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Located>> {
        Box::pin(self.spaces.space_with_task_anywhere(self, selector))
    }

    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>> {
        Box::pin(self.spaces.spaces_within(self, root))
    }

    fn being_removed(&self, space: &Space) -> bool {
        self.spaces.being_removed(space)
    }

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace(selector))
    }

    fn list_workspaces(&self) -> BoxFuture<'_, Result<Vec<Workspace>>> {
        Box::pin(self.spaces.list_workspaces())
    }

    fn read_spaces<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Box::pin(self.spaces.read_spaces(id))
    }

    fn worktree_accesses<'a>(
        &'a self,
        worktree: &'a shoal_ids::worktree_ids::WorktreeId,
    ) -> BoxFuture<'a, Result<Vec<shoal_daemon_base::callers::reach::worktrees::SpaceAccess>>> {
        Box::pin(std::future::ready(Ok(self
            .spaces
            .worktree_accesses(worktree))))
    }
}

impl shoal_coordination::daemon::Holds for StandIn {
    fn user_holds<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(std::future::ready(Ok(self.spaces.user_holds(id))))
    }

    fn approval_guard<'a>(
        &'a self,
        request: &'a ApprovalRequest,
    ) -> BoxFuture<'a, Result<Box<dyn Send>>> {
        Box::pin(async move {
            let guard = self.spaces.hold_decision_guard(self, request).await?;
            Ok(Box::new(guard) as Box<dyn Send>)
        })
    }
}

impl shoal_coordination::daemon::Merges for StandIn {
    fn ensure_current<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.ensure_merge_current(self, request))
    }
}

impl shoal_coordination::daemon::Files for StandIn {
    fn attach_files<'a>(
        &'a self,
        space: &'a Space,
        source: FileSource,
        message: &'a str,
        files: Vec<NewFile>,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Attaching>> {
        Box::pin(async move {
            let (space, attacher) = (
                space.clone().into(),
                self.spaces.attacher(self, caller).await,
            );
            self.spaces
                .attach_files(self, &space, source, message, files, &attacher)
                .await
        })
    }

    fn queue_with_files<'a>(
        &'a self,
        space: Space,
        alert: NewAlert,
        attachments: Vec<NewFile>,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<i64>> {
        shoal_coordination::daemon::Files::queue_with_files(
            &Absent,
            space,
            alert,
            attachments,
            caller,
        )
    }
}

impl shoal_coordination::daemon::Agents for StandIn {
    fn tracked_agents(&self) -> BoxFuture<'_, TrackedAgents> {
        Box::pin(self.spaces.tracked_agents(self))
    }

    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>> {
        self.supplied.executions.own_agents()
    }

    fn takes_first_turn<'a>(&'a self, _: &'a shoal_ids::space_ids::SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }
}
