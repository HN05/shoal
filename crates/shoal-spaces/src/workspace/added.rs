use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::issue::Claim;
use shoal_protocol::space_names::SpaceSelector;

use super::creation::{Holder, NewWorkspace};
use crate::Spaces;
use crate::conversions::to_workspace::WorkspaceConversion;
use crate::daemon::{Daemon, OpenIssue};
use crate::forge::items::reference::ItemInput;
use crate::model::{Space, SpaceLinks};
use crate::protocol::{
    CommitStart, CopySource, CreationOptions, WorktreeStart, operations::StartedWorkspace,
};
use crate::scope::Caller;

pub struct AddedWorktree {
    /// The repository the request names.
    pub repository: Option<RepositoryId>,
    /// The registered repository whose checkout the request was sent from.
    pub sent_from: Option<RepositoryId>,
    pub start: WorktreeStart,
    /// Where the worktree goes; a directory named after where it starts
    /// otherwise.
    pub path: Option<std::path::PathBuf>,
    pub git_profile: Option<String>,
    pub issue: Option<(ItemInput, Claim)>,
    pub options: CreationOptions,
}

/// The HEAD of a worktree a space adds.
pub enum AddedHead {
    /// A branch, from `base` when it is new.
    Branch {
        branch: String,
        base: Option<String>,
    },
    /// Detached, with no branch, at the commit a Git revision names.
    At(String),
    /// A copy of `source`'s files on a new branch, `branch` or else one
    /// named after the copied workspace's.
    Copy {
        source: CopySource,
        branch: Option<String>,
    },
}

impl Spaces {
    pub async fn add_worktree_for(
        &self,
        daemon: &Arc<dyn Daemon>,
        selector: Option<&SpaceSelector>,
        added: AddedWorktree,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        let space = match selector {
            Some(selector) => self.space(selector).await?,
            None => self.acting_space(&caller.space_id).await?,
        };
        let copied = self.copy_source_repository(&added).await?;
        let repository = added_repository(&space, &added, copied)?;
        if space.to_workspace().is_none() && space.repository_id().is_some() {
            let chat = (&SpaceSelector::id(&space.id), &space);
            return (self.give_chat_worktree(daemon, chat, added, env, caller)).await;
        }
        let selector = crate::repository::Selector::from(&repository);
        let checkout = daemon.repositories().repository(selector).await?.path;
        let head = (self.added_head(&**daemon, &space.links, &checkout, &added)).await?;
        let held = (repository, checkout.as_path(), head);
        (self.add_held_worktree(&**daemon, &space.id, held, added, caller)).await
    }

    async fn copy_source_repository(&self, added: &AddedWorktree) -> Result<Option<RepositoryId>> {
        match &added.start {
            WorktreeStart::Copy { source, .. } => Ok(Some(self.copied_repository(source).await?)),
            WorktreeStart::Branch { .. } | WorktreeStart::At(_) => Ok(None),
        }
    }

    async fn give_chat_worktree(
        &self,
        daemon: &Arc<dyn Daemon>,
        (selector, space): (&SpaceSelector, &Space),
        added: AddedWorktree,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        let checkout = self.chat_checkout_path(&**daemon, space).await?;
        let head = (self.added_head(&**daemon, &space.links, &checkout, &added)).await?;
        let conversion = own_worktree(head, added);
        (self.convert_to_workspace(daemon, selector, conversion, env, caller)).await
    }

    async fn added_head(
        &self,
        daemon: &dyn Daemon,
        links: &SpaceLinks,
        checkout: &std::path::Path,
        added: &AddedWorktree,
    ) -> Result<AddedHead> {
        let (branch, base) = match &added.start {
            WorktreeStart::Branch { branch, base } => (branch, base.clone()),
            WorktreeStart::At(revision) => return Ok(AddedHead::At(revision.clone())),
            WorktreeStart::Copy { source, branch } => {
                let branch = match (branch, &added.issue) {
                    (Some(branch), _) => Some(branch.clone()),
                    (None, Some((input, _))) => Some(issue_branch(daemon, checkout, input).await?),
                    (None, None) => None,
                };
                let source = source.clone();
                return Ok(AddedHead::Copy { source, branch });
            }
        };
        let branch = match branch {
            Some(branch) => branch.clone(),
            None => {
                let issue = naming_issue(added.issue.as_ref(), links)?;
                issue_branch(daemon, checkout, &issue).await?
            }
        };
        Ok(AddedHead::Branch { branch, base })
    }

    async fn add_held_worktree(
        &self,
        daemon: &dyn Daemon,
        holder: &SpaceId,
        (repository, checkout, head): (RepositoryId, &std::path::Path, AddedHead),
        added: AddedWorktree,
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        let warnings = match &added.issue {
            Some(issue) => {
                let space_in = (holder, &repository);
                (self.take_on_issue(daemon, space_in, checkout, issue, caller)).await?
            }
            None => Vec::new(),
        };
        let AddedWorktree {
            path,
            git_profile,
            options,
            ..
        } = added;
        let new = NewWorkspace {
            held_by: Some(Holder {
                space: holder.clone(),
                access: crate::model::Access::Write,
                builds_on: None,
            }),
            pending: !options.skip_setup,
            path,
            git_profile: git_profile.as_deref(),
            options,
            ..Default::default()
        };
        let workspace = match head {
            AddedHead::Branch { branch, base } => {
                (self.create_workspace_with(daemon, repository, branch, base, new)).await?
            }
            AddedHead::At(revision) => {
                let start = CommitStart::Revision(Some(revision));
                let repository = crate::repository::Selector::from(repository);
                (self.create_at_commit_start(daemon, repository, start, new)).await?
            }
            AddedHead::Copy { source, branch } => {
                let repository = crate::repository::Selector::from(repository);
                let place = super::CopyPlace::Branch(branch);
                (self.create_copy(daemon, repository, &source, place, new)).await?
            }
        };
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
        space_in: (&SpaceId, &RepositoryId),
        checkout: &std::path::Path,
        (input, claim): &(ItemInput, Claim),
        caller: &Caller,
    ) -> Result<Vec<String>> {
        let OpenIssue { url, title, .. } = daemon.items().read_open_issue(checkout, input).await?;
        let taken = (Some(title), *claim);
        (daemon
            .links()
            .set_issue_in(space_in, &url.into(), taken, caller))
        .await
    }
}

fn added_repository(
    space: &Space,
    added: &AddedWorktree,
    copied: Option<RepositoryId>,
) -> Result<RepositoryId> {
    let Some(own) = space.repository_id() else {
        return (added.repository.clone())
            .or(copied)
            .or_else(|| added.sent_from.clone())
            .context(
                "name the repository of the new worktree with --repo, or run in its checkout",
            );
    };
    ensure!(
        added.repository.as_ref().is_none_or(|named| named == own),
        "{} adds worktrees in its own repository; leave out --repo",
        space.name
    );
    Ok(own.clone())
}

async fn issue_branch(
    daemon: &dyn Daemon,
    checkout: &std::path::Path,
    input: &ItemInput,
) -> Result<String> {
    let OpenIssue { url, title, .. } = daemon.items().read_open_issue(checkout, input).await?;
    let number = url.issue()?.get();
    Ok(shoal_core::launches::workspace::issue_branch(
        number, &title,
    ))
}

fn naming_issue(taken: Option<&(ItemInput, Claim)>, links: &SpaceLinks) -> Result<ItemInput> {
    if let Some((input, _)) = taken {
        return Ok(input.clone());
    }
    (links.issue())
        .map(|linked| ItemInput::from(linked.url.clone()))
        .context("name the new worktree's branch, or pass --issue or link the space's issue first")
}

fn own_worktree(head: AddedHead, added: AddedWorktree) -> WorkspaceConversion {
    let (issue, claim) = added.issue.unzip();
    WorkspaceConversion {
        head,
        issue,
        claim: claim.unwrap_or_default(),
        path: added.path,
        git_profile: added.git_profile,
        options: added.options,
    }
}

#[cfg(test)]
mod tests;
