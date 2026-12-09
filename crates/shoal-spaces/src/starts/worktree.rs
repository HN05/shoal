//! The worktree step: adding the worktree a start asks for to its space.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, ensure};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;

use super::{NewSpace, home::Recorded};
use crate::{
    model::{OpenedWorkspace, Workspace},
    protocol::{CommitStart, CopySource, CreationOptions, operations::WorkspaceStart},
    repository::Selector,
    {
        scope::Caller,
        workspace::{CopyPlace, NewWorkspace},
    },
};

pub enum Worktree<'a> {
    /// A new worktree, or the workspace on its branch, its PR head or the
    /// record it names.
    Opening(Box<Opening<'a>>),
    /// The worktree of a child a workspace creates below it.
    Child(Child),
}

pub struct Opening<'a> {
    pub start: WorkspaceStart,
    pub base: Option<String>,
    pub new: NewWorkspace<'a>,
    pub parent: Option<SpaceId>,
}

/// On the new branch `name` from `base`, or a copy of `copy`, on `name` or a
/// branch named after the copied one's.
pub struct Child {
    pub name: Option<String>,
    pub copy: Option<CopySource>,
    pub base: Option<String>,
    pub options: CreationOptions,
}

impl Spaces {
    /// Adds `worktree` to the new space `new`, which it records with the
    /// worktree in one transaction, or opens the existing workspace that
    /// has it instead. A scoped `caller` takes over no workspace outside its
    /// scope.
    pub(super) async fn add_worktree(
        &self,
        daemon: &dyn Daemon,
        repository: RepositoryId,
        worktree: Worktree<'_>,
        new: NewSpace,
        caller: &Caller,
    ) -> Result<OpenedWorkspace> {
        match worktree {
            Worktree::Opening(mut opening) => {
                opening.new.options.name = new.name;
                if let Some(pooled) = new.pooled {
                    (opening.new.id, opening.new.number) = (Some(pooled.id), Some(pooled.number));
                }
                let repository = Selector::from(repository);
                (self.open_for_start(daemon, repository, *opening, new.parent, caller)).await
            }
            Worktree::Child(mut child) => {
                child.options.name = new.name;
                let parent = new.parent.context("a child names its parent")?;
                let workspace = self
                    .record_child(daemon, &parent, &repository, child)
                    .await?;
                Ok(OpenedWorkspace {
                    workspace,
                    reused: false,
                })
            }
        }
    }

    async fn record_child(
        &self,
        daemon: &dyn Daemon,
        parent: &SpaceId,
        repository: &RepositoryId,
        Child {
            name,
            copy,
            base,
            options,
        }: Child,
    ) -> Result<Workspace> {
        let Some(copy) = copy else {
            let name = name.context("name the child's branch")?;
            return self
                .create_child(daemon, &SpaceSelector::id(parent), name, base, options)
                .await;
        };
        ensure!(base.is_none(), "a copy starts from its source, not a base");
        let new = NewWorkspace {
            options,
            parent: Some(parent.clone()),
            ..Default::default()
        };
        let repository = Selector::from(repository.clone());
        (self.create_copy(daemon, repository, &copy, CopyPlace::Branch(name), new)).await
    }

    /// A new or existing branch gets a worktree its preparation creates. A
    /// workspace on that branch or its PR head, or the recorded one it
    /// names, is opened instead and keeps its place. A scoped `caller` takes
    /// over no workspace outside its subtree.
    async fn open_for_start(
        &self,
        daemon: &dyn Daemon,
        repository: Selector,
        Opening {
            start, base, new, ..
        }: Opening<'_>,
        parent: Option<SpaceId>,
        caller: &Caller,
    ) -> Result<OpenedWorkspace> {
        let placed = base.is_some() || new.path.is_some() || new.git_profile.is_some();
        // A new worktree waits for the preparation the start runs.
        let new = NewWorkspace {
            pending: !matches!(start, WorkspaceStart::Workspace(_)),
            ..new
        };
        match start {
            WorkspaceStart::Name(name) => {
                let workspace = self
                    .create_workspace_below(daemon, repository, name, base, new, parent)
                    .await?;
                Ok(OpenedWorkspace {
                    workspace,
                    reused: false,
                })
            }
            WorkspaceStart::Typed(name) => {
                let new = NewWorkspace {
                    exact_branch: true,
                    ..new
                };
                let workspace = self
                    .create_workspace_below(daemon, repository, name, base, new, parent)
                    .await?;
                Ok(OpenedWorkspace {
                    workspace,
                    reused: false,
                })
            }
            WorkspaceStart::Branch(branch) => {
                self.open_branch_below(daemon, repository, &branch, base, new, parent, caller)
                    .await
            }
            WorkspaceStart::Commit => {
                let new = NewWorkspace { parent, ..new };
                (self.open_at_commit(daemon, repository, base, new)).await
            }
            WorkspaceStart::Copy {
                source,
                branch,
                typed,
            } => {
                ensure!(base.is_none(), "a copy starts from its source, not a base");
                let new = NewWorkspace {
                    parent: parent.clone(),
                    exact_branch: typed,
                    ..new
                };
                let place = CopyPlace::Branch(branch);
                let workspace = self
                    .create_copy(daemon, repository, &source, place, new)
                    .await?;
                Ok(OpenedWorkspace {
                    workspace: self
                        .give_to_parent(daemon, &SpaceSelector::id(&workspace.id), parent)
                        .await?,
                    reused: false,
                })
            }
            WorkspaceStart::PullHead { url, head } => {
                ensure!(
                    !placed,
                    "a workspace at a PR's head takes no base, path or Git profile"
                );
                let new = NewWorkspace { parent, ..new };
                (self.open_pull_head(daemon, repository, url, head, new, caller)).await
            }
            WorkspaceStart::Workspace(workspace) => {
                ensure!(
                    !placed && parent.is_none(),
                    "an existing workspace takes no base, path, Git profile or parent"
                );
                let repository = daemon.repositories().repository(repository).await?;
                let workspace = self.workspace(&workspace).await?;
                ensure!(
                    workspace.repository_id() == &repository.id,
                    "workspace {} is not in the requested repository",
                    workspace.name
                );
                self.reopen_workspace(daemon, &SpaceSelector::id(&workspace.id))
                    .await
            }
        }
    }
}

impl Spaces {
    /// A new workspace at `base`, else at the default branch's head, without
    /// a branch or setup.
    async fn open_at_commit(
        &self,
        daemon: &dyn Daemon,
        repository: Selector,
        base: Option<String>,
        mut new: NewWorkspace<'_>,
    ) -> Result<OpenedWorkspace> {
        ensure!(
            new.path.is_none() && new.git_profile.is_none(),
            "a workspace at a commit takes no path or Git profile"
        );
        new.options.skip_setup = true;
        let start = CommitStart::Revision(base);
        let workspace = self
            .create_at_commit_start(daemon, repository, start, new)
            .await?;
        Ok(OpenedWorkspace {
            workspace,
            reused: false,
        })
    }
}

impl From<OpenedWorkspace> for Recorded {
    fn from(OpenedWorkspace { workspace, reused }: OpenedWorkspace) -> Self {
        Self {
            space: workspace.into(),
            reused,
            awaits_preparation: !reused,
        }
    }
}
