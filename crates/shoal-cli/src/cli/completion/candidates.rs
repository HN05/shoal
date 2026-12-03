//! The candidates for a target: Shoal's records from this machine's daemon,
//! and the current repository's branches, each lookup under a short limit.
use std::{ffi::OsStr, future::Future, time::Duration};

use anyhow::{Context as _, Result};
use clap_complete::engine::CompletionCandidate;

use super::{decorate::Target, typed::Typed};
use crate::{
    client::connection::CommandPaths,
    model::Workspace,
    workspace_context::{ScopeOrder, WorkspaceContext},
};

mod coordination;
mod leases;
mod repository;
pub(super) mod spaces;

impl Typed {
    pub(super) fn complete(&self, target: Target, current: &OsStr) -> Vec<CompletionCandidate> {
        let Some(current) = current.to_str() else {
            return vec![];
        };
        let target = match target {
            Target::RemovedSpaces => self.restore.target(),
            target => target,
        };
        if matches!(target, Target::Commands) {
            return self
                .command_names()
                .into_iter()
                .filter(|name| name.starts_with(current))
                .map(CompletionCandidate::new)
                .collect();
        }
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return vec![];
        };
        let values = runtime.block_on(live(self.candidates(target, current)));
        let Ok(mut values) = values else {
            return vec![];
        };
        let workspaces = matches!(
            target,
            Target::Workspaces | Target::Spaces | Target::ResumeSpaces | Target::RemovedSpaces
        );
        values.retain(|value| {
            value.get_value().to_str().is_some_and(|s| {
                s.starts_with(current)
                    && !s.chars().any(char::is_control)
                    && !(workspaces && s != current && self.named.iter().any(|name| name == s))
            })
        });
        values.sort_by(|a, b| a.get_value().cmp(b.get_value()));
        values.dedup_by(|a, b| a.get_value() == b.get_value());
        values
    }

    async fn candidates(&self, target: Target, current: &str) -> Result<Vec<CompletionCandidate>> {
        if matches!(target, Target::Refs | Target::Branches) {
            let directory = self.directory.as_deref().context("no current directory")?;
            return repository::branch_candidates(directory, target).await;
        }
        let paths = self.paths()?;
        match target {
            Target::Repositories => {
                let repositories = crate::client::repositories::list(&paths).await?;
                return Ok(repository::repository_candidates(&repositories, current));
            }
            Target::ApprovalRequests => return coordination::approval_requests(&paths).await,
            Target::Threads => return coordination::threads(&paths).await,
            Target::RemovedSpaces => return spaces::removed(&paths).await,
            _ => {}
        }
        let workspaces = crate::client::spaces::list(&paths).await?.into_workspaces();
        match target {
            Target::Workspaces | Target::Spaces => {
                self.live_spaces(&paths, &workspaces, target).await
            }
            Target::ResumeSpaces => spaces::resumable(&paths, workspaces).await,
            _ => {
                let workspace = self
                    .workspace(&workspaces)
                    .context("no current workspace")?;
                self.lease_names(&paths, &workspace.id, target).await
            }
        }
    }

    /// The explicitly typed workspace, else the one containing the current
    /// directory, else the scoped execution's own workspace.
    fn workspace<'a>(&self, workspaces: &'a [Workspace]) -> Option<&'a Workspace> {
        WorkspaceContext::from_directory(workspaces, self.directory.as_deref()).resolve(
            self.workspace.as_ref(),
            self.workspace_scoping(),
            ScopeOrder::AfterDirectory,
        )
    }
}

pub(super) async fn live<T>(lookup: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(Duration::from_millis(500), lookup)
        .await
        .context("live completion lookup timed out")?
}
