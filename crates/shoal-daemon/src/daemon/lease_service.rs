//! What leases need of the rest of the daemon, which [`Manager`] gives
//! them.
use shoal_store::Write;
use shoal_store::transitions::Transition;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_agents::messages::Delivery;
use shoal_daemon_base::notifications::Coordinators;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_leases::daemon::{
    Agents, ApprovalRecords, Approvals, Daemon, Demos, Hooks, Messages, Queue, Records,
    Repositories, RepositoryRecords, Settings, SpaceRecords, Spaces, Unborrowable,
};
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::time::UnixTime;
use shoal_schedule::priority::Priority;

use super::{
    Manager,
    approvals::{self, ApprovalRequest, Target},
    log,
    scope::Caller,
    store,
};
use crate::{
    config::{Config, Effective},
    hooks::{self, Hook, HookKind},
    model::{Repository, Space, Workspace},
    state::WorkspaceState,
};

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn hooks(&self) -> &dyn Hooks {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn agents(&self) -> &dyn Agents {
        self
    }

    fn queue(&self) -> &dyn Queue {
        self
    }

    fn demos(&self) -> &dyn Demos {
        self
    }

    fn messages(&self) -> &dyn Messages {
        self
    }

    fn approvals(&self) -> &dyn Approvals {
        self
    }

    fn coordinators(&self) -> &dyn Coordinators {
        self
    }
}

impl Spaces for Manager {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space(selector))
    }

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace(selector))
    }

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace_by_id(id))
    }

    fn touch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(self.spaces.touch(id))
    }

    fn fail_setup<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, Result<()>> {
        let (ready, failed) = ([WorkspaceState::Ready], WorkspaceState::Failed);
        Box::pin(async move {
            match (self.spaces.move_state(id, &ready, failed, Some(message))).await? {
                // A workspace another operation took is that operation's.
                Transition::Moved | Transition::Stale(_) | Transition::Gone => Ok(()),
            }
        })
    }
}

impl Settings for Manager {
    fn settings<'a>(
        &'a self,
        config: &'a Config,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(
            self.repositories
                .workspace_settings_from(self, config, workspace),
        )
    }

    fn space_settings<'a>(
        &'a self,
        config: &'a Config,
        space: &'a Space,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(
            self.repositories
                .space_settings_from(self, config, space, None),
        )
    }
}

impl Hooks for Manager {
    fn hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        kind: HookKind,
    ) -> BoxFuture<'a, Result<Option<PathBuf>>> {
        Box::pin(self.spaces.workspace_hook(self, workspace, kind))
    }

    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.verify_worktree(self, workspace))
    }

    fn run_hook<'a>(
        &'a self,
        workspace: &'a Workspace,
        hook: Hook<'a>,
        executable: &'a Path,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let settings = self
                .repositories
                .workspace_settings(self, workspace)
                .await?;
            let repository = workspace.repository_id();
            let environment =
                (self
                    .spaces
                    .hook_environment(self, workspace, Some(repository), &settings))
                .await?;
            let process = (&self.paths, self.config_state.inherited());
            hooks::run_detached(hook, workspace, executable, process, &environment).await
        })
    }
}

impl Repositories for Manager {
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        Box::pin(self.repositories.list())
    }
}

impl Agents for Manager {
    fn caller_agent<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Option<SpaceId>> {
        Box::pin(async move { Some(self.agents.caller_agent(caller).await?.space_id) })
    }

    fn recorded_executions(&self) -> BoxFuture<'_, Result<HashSet<ExecutionId>>> {
        Box::pin(self.store.read(recorded_executions))
    }

    fn agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Box::pin(self.agents.agent_spaces())
    }

    fn asleep_agents(&self) -> BoxFuture<'_, Result<HashMap<SpaceId, UnixTime>>> {
        Box::pin(self.agents.asleep_agents())
    }
}

impl Queue for Manager {
    fn has_queued_launch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.agents.has_queued_launch(id))
    }

    fn ranked_spaces<'a>(
        &'a self,
        ids: &'a [SpaceId],
    ) -> BoxFuture<'a, Result<Vec<(SpaceId, Priority)>>> {
        Box::pin(self.agents.ranked_spaces(self, ids))
    }
}

impl Demos for Manager {
    fn runs_demo<'a>(&'a self, execution: &'a ExecutionId) -> BoxFuture<'a, Result<bool>> {
        let execution = execution.to_owned();
        Box::pin(
            self.store
                .read(move |db| shoal_demos::records::runs_demo(db, &execution)),
        )
    }
}

impl Messages for Manager {
    fn tell_agent<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let kind = AlertKind::LeaseTaken;
            let told =
                self.agents
                    .queue_agent_message_delivered(id, kind, message, Delivery::NextTurn);
            if let Err(error) = told.await {
                log!("the agent of {id} was not told of a lease taken back: {error:#}");
            }
        })
    }
}

/// Every execution with a record.
fn recorded_executions(db: &Connection) -> Result<HashSet<ExecutionId>> {
    let mut statement = db.prepare("SELECT id FROM executions")?;
    let ids = statement.query_map([], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

impl Approvals for Manager {
    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        Box::pin(self.coordination.notify_approval(self, request))
    }
}

/// The records of the daemon's other subsystems, as leases read and write
/// them in their own transactions: approval requests, registered
/// repositories and spaces.
pub(super) struct DaemonRecords;

impl Records for DaemonRecords {
    fn approvals(&self) -> &dyn ApprovalRecords {
        self
    }

    fn repositories(&self) -> &dyn RepositoryRecords {
        self
    }

    fn spaces(&self) -> &dyn SpaceRecords {
        self
    }
}

impl ApprovalRecords for DaemonRecords {
    fn check_approval(
        &self,
        tx: &Write<'_>,
        request: ApprovalRequest,
    ) -> Result<Option<ApprovalRequest>> {
        approvals::check(tx, request)
    }

    fn release_approval(
        &self,
        tx: &Write<'_>,
        owner: &SpaceId,
        target: &Target,
        name: &str,
    ) -> Result<bool> {
        approvals::release(tx, owner, target, name)
    }

    fn current_approval(
        &self,
        db: &Connection,
        owner: &SpaceId,
        target: &Target,
        name: &str,
    ) -> Result<Option<ApprovalRequest>> {
        approvals::current(db, owner, target, name)
    }
}

impl RepositoryRecords for DaemonRecords {
    fn unborrowable(
        &self,
        db: &Connection,
        repository: &Repository,
    ) -> Result<Option<Unborrowable>> {
        let path = repository
            .path
            .to_str()
            .context("repository path is not UTF-8")?;
        let id = &repository.id;
        let registered = "SELECT 1 FROM repositories WHERE id=?1 AND path=?2";
        if !store::exists(db, registered, params![id, path])? {
            return Ok(Some(Unborrowable::Registration));
        }
        if store::repository_removing(db, id)? {
            return Ok(Some(Unborrowable::Removal));
        }
        if store::repository_moving(db, id)? {
            return Ok(Some(Unborrowable::Move));
        }
        let worktree = "SELECT 1 FROM workspaces WHERE path=?1";
        Ok(store::exists(db, worktree, [path])?.then_some(Unborrowable::Worktree))
    }
}

impl SpaceRecords for DaemonRecords {
    fn space_name(&self, db: &Connection, id: &SpaceId) -> Result<Option<SpaceName>> {
        super::spaces::space_name(db, id)
    }

    fn space_repository(&self, db: &Connection, id: &SpaceId) -> Result<Option<RepositoryId>> {
        let repository = "SELECT repository_id FROM spaces WHERE id=?1";
        let found = db
            .query_row(repository, [id], |row| row.get(0))
            .optional()?;
        Ok(found.flatten())
    }
}

#[cfg(test)]
mod tests;
