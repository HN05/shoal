//! A worktree a space adds beside the one its agent works in, which it
//! writes and holds.
use anyhow::{Context as _, Result};
use shoal_protocol::links::issue::Claim;
use shoal_protocol::space_names::SpaceSelector;

use super::creation::{Holder, NewWorkspace};
use crate::Spaces;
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
    /// Adds a worktree that the space `selector` names writes and holds,
    /// while its agent goes on working where it does. The worktree waits
    /// for its preparation, which its setup runs, unless `added` skips
    /// setup.
    pub async fn add_held_worktree(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        added: AddedWorktree,
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        let space = self.space(selector).await?;
        let worker = (space.to_workspace()).with_context(|| {
            format!(
                "{} works in no worktree; shoal convert workspace gives it one",
                space.name
            )
        })?;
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

#[cfg(test)]
mod tests;
