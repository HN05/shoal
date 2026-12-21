use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::Result;
use shoal_protocol::links::issue::Claim;
use shoal_protocol::space_names::SpaceSelector;

use super::creation::{Holder, NewWorkspace};
use crate::Spaces;
use crate::conversions::to_workspace::WorkspaceConversion;
use crate::daemon::{Daemon, OpenIssue};
use crate::forge::items::reference::ItemInput;
use crate::model::Space;
use crate::protocol::{CreationOptions, operations::StartedWorkspace};
use crate::scope::Caller;

pub struct AddedWorktree {
    pub branch: String,
    pub base: Option<String>,
    pub issue: Option<(ItemInput, Claim)>,
    pub options: CreationOptions,
}

impl Spaces {
    pub async fn add_worktree_for(
        &self,
        daemon: &Arc<dyn Daemon>,
        selector: &SpaceSelector,
        added: AddedWorktree,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        let space = self.space(selector).await?;
        match space.to_workspace() {
            Some(worker) => (self.add_held_worktree(&**daemon, space, worker, added, caller)).await,
            None => {
                let conversion = own_worktree(added);
                (self.convert_to_workspace(daemon, selector, conversion, env, caller)).await
            }
        }
    }

    async fn add_held_worktree(
        &self,
        daemon: &dyn Daemon,
        space: Space,
        worker: crate::model::Workspace,
        added: AddedWorktree,
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        let warnings = match &added.issue {
            Some(issue) => self.take_on_issue(daemon, &space, issue, caller).await?,
            None => Vec::new(),
        };
        let AddedWorktree {
            branch,
            base,
            options,
            ..
        } = added;
        let new = NewWorkspace {
            held_by: Some(Holder {
                space: space.id.clone(),
                access: crate::model::Access::Write,
                builds_on: None,
            }),
            pending: !options.skip_setup,
            options,
            ..Default::default()
        };
        let repository = worker.repository_id().clone();
        let workspace = (self.create_workspace_with(daemon, repository, branch, base, new)).await?;
        Ok(StartedWorkspace {
            operation: None,
            workspace: Box::new(workspace),
            reused: false,
            entry: None,
            warnings,
        })
    }

    pub(crate) async fn take_on_issue(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        (input, claim): &(ItemInput, Claim),
        caller: &Caller,
    ) -> Result<Vec<String>> {
        let checkout = self.chat_checkout_path(daemon, space).await?;
        let OpenIssue { url, title, .. } = daemon.items().read_open_issue(&checkout, input).await?;
        let selector = SpaceSelector::id(&space.id);
        (daemon
            .links()
            .set_issue(&selector, &url.into(), (Some(title), *claim), caller))
        .await
    }
}

fn own_worktree(added: AddedWorktree) -> WorkspaceConversion {
    let (issue, claim) = added.issue.unzip();
    WorkspaceConversion {
        branch: added.branch,
        issue,
        claim: claim.unwrap_or_default(),
        base: added.base,
        options: added.options,
    }
}

#[cfg(test)]
mod tests;
