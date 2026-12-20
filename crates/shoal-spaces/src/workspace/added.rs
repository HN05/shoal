//! A worktree a space adds: beside the one its agent works in, which it
//! writes and holds, or for a chat, which works there from then on.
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

/// A worktree on a new branch `branch`, from `base`, for a space that
/// takes on `issue` first, as its claim says.
pub struct AddedWorktree {
    pub branch: String,
    pub base: Option<String>,
    pub issue: Option<(ItemInput, Claim)>,
    pub options: CreationOptions,
}

impl Spaces {
    /// Adds a worktree for the space `selector` names. A space that works
    /// in a worktree holds the new one. A chat works in it once its
    /// preparation, which runs with `env`, ends, and its agent restarts
    /// there after its turn, in the mode it has.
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
                let conversion = own_worktree(&space, added);
                (self.convert_to_workspace(daemon, selector, conversion, env, caller)).await
            }
        }
    }

    /// Adds a worktree that `space`, which works in `worker`, writes and
    /// holds, while its agent goes on working where it does. The worktree
    /// waits for its preparation, which its setup runs, unless `added`
    /// skips setup.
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

    /// Links the issue `input` names to `space`, which takes it on as
    /// `claim` says. Assigns as `caller`'s account on the forge and returns
    /// what that warns of.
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

/// The chat `chat` working in the worktree `added` describes, in the mode
/// its agent has.
fn own_worktree(chat: &Space, added: AddedWorktree) -> WorkspaceConversion {
    let (issue, claim) = added.issue.unzip();
    WorkspaceConversion {
        branch: added.branch,
        issue,
        claim: claim.unwrap_or_default(),
        base: added.base,
        options: added.options,
        mode: (chat.mode.clone()).unwrap_or_else(crate::model::chat_mode),
        agent: Default::default(),
    }
}

#[cfg(test)]
mod tests;
