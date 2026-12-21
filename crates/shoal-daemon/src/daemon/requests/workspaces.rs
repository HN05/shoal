//! The daemon's answers to [`WorkspaceMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use shoal_daemon_base::callers::reach::{Need, Question, Reading};
use shoal_daemon_base::permitted_actions::Action;
use std::sync::Arc;

use anyhow::Result;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
    workspace,
};
use crate::config::permissions::PermissionKey;
use crate::protocol::{Body, WorkspaceMethod};
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::refusal::Reason;
use shoal_protocol::{scope_tokens::ScopeToken, space_names::SpaceSelector};

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: WorkspaceMethod,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        WorkspaceMethod::OpenBranch {
            path,
            repository,
            branch,
            git_profile,
            base,
            parent,
            options,
        } => {
            let new = workspace::NewWorkspace {
                git_profile: git_profile.as_deref(),
                path,
                options,
                ..Default::default()
            };
            Body::OpenedWorkspace(
                manager
                    .spaces
                    .open_branch_below(
                        &**manager,
                        repository,
                        &branch,
                        base,
                        new,
                        manager
                            .spaces
                            .parent_space_id(&**manager, parent.as_ref())
                            .await?,
                        caller,
                    )
                    .await?,
            )
        }
        WorkspaceMethod::CreateWorkspace {
            path,
            repository,
            name,
            base,
            git_profile,
            parent,
            options,
        } => {
            let new = workspace::NewWorkspace {
                git_profile: git_profile.as_deref(),
                path,
                options,
                ..Default::default()
            };
            Body::Workspace(
                manager
                    .spaces
                    .create_workspace_below(
                        &**manager,
                        repository,
                        name,
                        base,
                        new,
                        manager
                            .spaces
                            .parent_space_id(&**manager, parent.as_ref())
                            .await?,
                    )
                    .await?,
            )
        }
        WorkspaceMethod::CreateCommitWorkspace {
            repository,
            parent,
            start,
            options,
        } => Body::Workspace(
            manager
                .spaces
                .create_commit_workspace(
                    &**manager,
                    repository,
                    (
                        manager
                            .spaces
                            .parent_space_id(&**manager, parent.as_ref())
                            .await?,
                        caller,
                    ),
                    start,
                    options,
                )
                .await?,
        ),
        WorkspaceMethod::OpenPullHead {
            repository,
            url,
            head,
            parent,
            options,
        } => Body::OpenedWorkspace(
            manager
                .spaces
                .open_pull_head(
                    &**manager,
                    repository,
                    url,
                    head,
                    workspace::NewWorkspace {
                        parent: manager
                            .spaces
                            .parent_space_id(&**manager, parent.as_ref())
                            .await?,
                        options,
                        ..Default::default()
                    },
                    caller,
                )
                .await?,
        ),
        WorkspaceMethod::ReopenWorkspace { workspace } => Body::OpenedWorkspace(
            manager
                .spaces
                .reopen_workspace(&**manager, &workspace)
                .await?,
        ),
        WorkspaceMethod::CreateChild {
            parent,
            name,
            base,
            options,
        } => Body::Workspace(
            manager
                .spaces
                .create_child(&**manager, &parent, name, base, options)
                .await?,
        ),
        WorkspaceMethod::AddWorktree {
            space,
            repository,
            directory,
            start,
            path,
            git_profile,
            issue,
            claim,
            options,
            env,
        } => {
            // A chat's preparation runs in an operation, whose worker an
            // exit would cut off.
            manager.gates.admit()?;
            let repository = match repository {
                Some(named) => Some(manager.repositories.repository(named).await?.id),
                None => None,
            };
            let added = shoal_spaces::workspace::added::AddedWorktree {
                repository,
                sent_from: directory_repository(manager, caller, directory).await?,
                linked_from: linked_repository(manager, caller, &start).await?,
                start,
                path,
                git_profile,
                issue: issue.map(|issue| (issue, claim)),
                options,
            };
            Body::WorkspaceStarted(
                (manager.spaces)
                    .add_worktree_for(&manager.daemon(), space.as_ref(), added, env, caller)
                    .await?,
            )
        }
        WorkspaceMethod::AdoptWorkspace {
            repository,
            path,
            copy,
        } => Body::Workspace(
            manager
                .spaces
                .adopt_workspace(&**manager, &repository, &path, copy)
                .await?,
        ),
        WorkspaceMethod::RenameBranch { workspace, branch } => Body::Workspace(
            manager
                .spaces
                .rename_branch(&**manager, &workspace, &branch, caller.execution_id())
                .await?,
        ),
        WorkspaceMethod::CreateBranch { workspace, branch } => Body::Workspace(
            manager
                .spaces
                .create_branch(
                    &**manager,
                    &workspace,
                    &branch,
                    caller.execution_id(),
                    caller,
                )
                .await?,
        ),
        WorkspaceMethod::UntrackedWorktrees => {
            let listed = manager.spaces.untracked_worktrees(&**manager).await;
            return Ok(Answer::pages(listed, Body::UntrackedWorktrees));
        }
        WorkspaceMethod::CheckBaseWorkspace { workspace, base } => {
            manager
                .spaces
                .check_base_workspace(&workspace, &base)
                .await?;
            Body::Ok
        }
        WorkspaceMethod::SetBaseWorkspace { workspace, base } => {
            Body::Workspace(manager.spaces.set_base_workspace(&workspace, base).await?)
        }
        WorkspaceMethod::VerifyWorkspace {
            workspace,
            on_branch,
        } => Body::Workspace(
            manager
                .spaces
                .verify_workspace(&**manager, &workspace, on_branch)
                .await?,
        ),
        WorkspaceMethod::FastForwardWorkspace { workspace, branch } => Body::FastForwarded(
            manager
                .spaces
                .fast_forward_workspace(&**manager, &workspace, &branch)
                .await?,
        ),
        WorkspaceMethod::RevertMerge {
            workspace,
            merged,
            message,
            start,
        } => {
            let spaces = &manager.spaces;
            let reverting = (&merged, message.as_str(), &start);
            (spaces.revert_merge(&**manager, &workspace, reverting)).await?;
            Body::Ok
        }
        WorkspaceMethod::RefreshWorkspace { workspace } => Body::Refreshed(
            manager
                .spaces
                .refresh_workspace(&**manager, &workspace, caller)
                .await?,
        ),
        WorkspaceMethod::InspectWorkspace {
            workspace,
            worktree,
        } => {
            let mut inspection = manager
                .spaces
                .inspect_workspace_at(&**manager, &workspace, worktree.as_ref())
                .await?;
            inspection.machine = super::forwarded::answering_machine(manager, scope).await?;
            Body::Inspection(inspection)
        }
        WorkspaceMethod::CopyOrigin { source } => {
            Body::CopyOrigin(manager.spaces.copy_origin(&source).await?)
        }
        WorkspaceMethod::KeepAgentEnvironment {
            workspace,
            environment,
        } => {
            manager
                .agents
                .keep_agent_environment(&**manager, &workspace, environment)
                .await?;
            Body::Ok
        }
        WorkspaceMethod::CreatePendingWorktree {
            workspace,
            worktree,
        } => Body::Workspace(
            manager
                .spaces
                .create_pending_worktree(&**manager, &workspace, worktree.as_ref())
                .await?,
        ),
        WorkspaceMethod::WorkspaceHook {
            workspace,
            worktree,
            kind,
        } => Body::Hook(
            manager
                .spaces
                .selected_workspace_hook(&**manager, &workspace, worktree.as_ref(), kind)
                .await?,
        ),
    }))
}

/// The registered repository whose checkout `directory`, the one a request
/// was sent from, lies in, if any.
async fn directory_repository(
    manager: &Manager,
    caller: &Caller,
    directory: Option<std::path::PathBuf>,
) -> Result<Option<shoal_ids::repository_ids::RepositoryId>> {
    let Some(directory) = directory else {
        return Ok(None);
    };
    let current = shoal_selectors::Current::Repository;
    let resolved = shoal_resolver::resolve_current(manager, caller, Some(&directory), current);
    let resolved = match resolved.await {
        Ok(resolved) => resolved,
        Err(error) if Reason::of(&error) == Some(Reason::NotFound) => return Ok(None),
        Err(error) => return Err(error),
    };
    let shoal_protocol::entities::Entity::Repository { id, .. } = resolved.entity else {
        anyhow::bail!("{} is no repository", resolved.selector);
    };
    Ok(Some(id))
}

/// The registered repository, among those `caller` sees, whose linked
/// worktree `start` adopts or copies, by its Git directory or else its
/// origin, when one is.
async fn linked_repository(
    manager: &Manager,
    caller: &Caller,
    start: &crate::protocol::WorktreeStart,
) -> Result<Option<shoal_ids::repository_ids::RepositoryId>> {
    use crate::protocol::WorktreeStart;
    let (WorktreeStart::Adopt(path) | WorktreeStart::CopyLinked { path, .. }) = start else {
        return Ok(None);
    };
    let visible = (manager.coordination)
        .visible_repositories(manager, caller)
        .await?;
    let found = shoal_repositories::worktree_owner::worktree_repository(path, visible).await?;
    Ok(match found {
        crate::model::WorktreeRepository::Owner(repository) => Some(repository),
        crate::model::WorktreeRepository::Candidates(_) => None,
    })
}

impl Checked for WorkspaceMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::SetBaseWorkspace { base: None, .. } => Some(TargetCheck::StackedWorkspace),
            Self::CheckBaseWorkspace { .. } | Self::SetBaseWorkspace { base: Some(_), .. } => {
                Some(TargetCheck::Workspace)
            }
            Self::ReopenWorkspace { .. }
            | Self::FastForwardWorkspace { .. }
            | Self::RefreshWorkspace { .. } => Some(TargetCheck::ReadyWorkspace),
            // A crash after a revert's commit leaves its workspace failed,
            // and the request finds the commit there.
            Self::RenameBranch { .. } | Self::CreateBranch { .. } | Self::RevertMerge { .. } => {
                Some(TargetCheck::SettledWorkspace)
            }
            // Only a ready workspace's current files are copied.
            Self::CopyOrigin { source } => Some(match source.checkpoint {
                None => TargetCheck::ReadyWorkspace,
                Some(_) => TargetCheck::Workspace,
            }),
            // A worktree the space writes need not be the one it works in;
            // the request checks the space's access to it.
            Self::InspectWorkspace {
                worktree: Some(_), ..
            }
            | Self::CreatePendingWorktree {
                worktree: Some(_), ..
            }
            | Self::WorkspaceHook {
                worktree: Some(_), ..
            } => Some(TargetCheck::Space),
            Self::InspectWorkspace { .. }
            | Self::VerifyWorkspace { .. }
            | Self::KeepAgentEnvironment { .. }
            | Self::CreatePendingWorktree { .. }
            | Self::WorkspaceHook { .. } => Some(TargetCheck::Workspace),
            Self::OpenBranch { .. }
            | Self::CreateWorkspace { .. }
            | Self::CreateChild { .. }
            | Self::AddWorktree { .. }
            | Self::CreateCommitWorkspace { .. }
            | Self::OpenPullHead { .. }
            | Self::AdoptWorkspace { .. }
            | Self::UntrackedWorktrees => None,
        }
    }
}

impl Scoped for WorkspaceMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        // The copy's source and the parent are refused together, so that
        // the command asks to reach both at once.
        if let WorkspaceMethod::CreateCommitWorkspace {
            start: crate::protocol::CommitStart::Copy(source),
            parent,
            ..
        } = self
        {
            let copied = (manager.coordination)
                .copy_within(manager, caller, source)
                .await;
            let placed = (manager.coordination)
                .parent_below(manager, caller, parent)
                .await;
            OutsideReach::together([copied, placed])?;
        }
        // A copy's source is confined as a copy that starts a space is.
        if let WorkspaceMethod::AddWorktree {
            start: crate::protocol::WorktreeStart::Copy { source, .. },
            ..
        } = self
        {
            (manager.coordination)
                .copy_within(manager, caller, source)
                .await?;
        }
        Ok(match self {
            // Adopting or copying a worktree Shoal does not own takes the
            // admin permission, as `shoal adopt` did.
            WorkspaceMethod::AddWorktree {
                start:
                    crate::protocol::WorktreeStart::Adopt(_)
                    | crate::protocol::WorktreeStart::CopyLinked { .. },
                ..
            } => adopting(manager, caller, self).await?,
            // A worktree for the caller's own space.
            WorkspaceMethod::AddWorktree { space: None, .. } => None,
            // A copy's source is confined as a copy that starts a space is,
            // which tells a scoped caller what to do about a removed one.
            WorkspaceMethod::CopyOrigin { source } => {
                manager
                    .coordination
                    .copy_within(manager, caller, source)
                    .await?;
                None
            }
            // A workspace opens below the caller's own space unless it names
            // another in its scope, which must be in its repository.
            WorkspaceMethod::OpenBranch { parent, .. }
            | WorkspaceMethod::CreateWorkspace { parent, .. }
            | WorkspaceMethod::CreateCommitWorkspace { parent, .. }
            | WorkspaceMethod::OpenPullHead { parent, .. } => {
                manager
                    .coordination
                    .parent_below(manager, caller, parent)
                    .await?;
                None
            }
            WorkspaceMethod::CheckBaseWorkspace { workspace, .. }
            | WorkspaceMethod::SetBaseWorkspace { workspace, .. }
            | WorkspaceMethod::RenameBranch { workspace, .. }
            | WorkspaceMethod::CreateBranch { workspace, .. }
            | WorkspaceMethod::CreateChild {
                parent: workspace, ..
            }
            | WorkspaceMethod::AddWorktree {
                space: Some(workspace),
                ..
            }
            | WorkspaceMethod::InspectWorkspace { workspace, .. }
            | WorkspaceMethod::VerifyWorkspace { workspace, .. }
            | WorkspaceMethod::FastForwardWorkspace { workspace, .. }
            | WorkspaceMethod::RevertMerge { workspace, .. }
            | WorkspaceMethod::RefreshWorkspace { workspace }
            | WorkspaceMethod::WorkspaceHook { workspace, .. }
            | WorkspaceMethod::CreatePendingWorktree { workspace, .. }
            | WorkspaceMethod::KeepAgentEnvironment { workspace, .. } => Some(workspace),
            // The inbox lists them with the user's notifications.
            WorkspaceMethod::UntrackedWorktrees => {
                let action = Action::new(PermissionKey::Notifications, "the untracked worktrees");
                manager
                    .coordination
                    .authorize_action(manager, caller, action)
                    .await?;
                None
            }
            WorkspaceMethod::ReopenWorkspace { .. } | WorkspaceMethod::AdoptWorkspace { .. } => {
                administer(manager, caller, self).await?
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            WorkspaceMethod::InspectWorkspace { .. } => Need::Read(Reading::Only),
            WorkspaceMethod::UntrackedWorktrees
            | WorkspaceMethod::CheckBaseWorkspace { .. }
            | WorkspaceMethod::CopyOrigin { .. } => Need::ReadControlled(Reading::Only),
            WorkspaceMethod::OpenBranch { .. }
            | WorkspaceMethod::CreateWorkspace { .. }
            | WorkspaceMethod::ReopenWorkspace { .. }
            | WorkspaceMethod::CreateChild { .. }
            | WorkspaceMethod::AddWorktree { .. }
            | WorkspaceMethod::CreateCommitWorkspace { .. }
            | WorkspaceMethod::OpenPullHead { .. }
            | WorkspaceMethod::AdoptWorkspace { .. }
            | WorkspaceMethod::RenameBranch { .. }
            | WorkspaceMethod::CreateBranch { .. }
            | WorkspaceMethod::SetBaseWorkspace { .. }
            | WorkspaceMethod::VerifyWorkspace { .. }
            | WorkspaceMethod::FastForwardWorkspace { .. }
            | WorkspaceMethod::RevertMerge { .. }
            | WorkspaceMethod::RefreshWorkspace { .. }
            | WorkspaceMethod::KeepAgentEnvironment { .. }
            | WorkspaceMethod::CreatePendingWorktree { .. }
            | WorkspaceMethod::WorkspaceHook { .. } => Need::Control,
        }
    }
}

/// Let `caller` send `method`, which the `admin` permission governs, in its
/// own repository where it adopts a worktree there, returning the space it
/// acts on, which its scope must reach before it asks approval.
async fn administer<'a>(
    manager: &Manager,
    caller: &Caller,
    method: &'a mut WorkspaceMethod,
) -> Result<Option<&'a mut SpaceSelector>> {
    let repository = match method {
        WorkspaceMethod::AdoptWorkspace { repository, .. } => {
            const REFUSAL: &str = "scoped processes adopt worktrees only in their own repository";
            *repository = manager
                .coordination
                .own_repository(manager, caller, repository, REFUSAL)
                .await?;
            Some(manager.repositories.repository(&*repository).await?.id)
        }
        WorkspaceMethod::OpenBranch { .. }
        | WorkspaceMethod::CreateWorkspace { .. }
        | WorkspaceMethod::ReopenWorkspace { .. }
        | WorkspaceMethod::CreateChild { .. }
        | WorkspaceMethod::AddWorktree { .. }
        | WorkspaceMethod::CreateCommitWorkspace { .. }
        | WorkspaceMethod::OpenPullHead { .. }
        | WorkspaceMethod::RenameBranch { .. }
        | WorkspaceMethod::CreateBranch { .. }
        | WorkspaceMethod::UntrackedWorktrees
        | WorkspaceMethod::CheckBaseWorkspace { .. }
        | WorkspaceMethod::SetBaseWorkspace { .. }
        | WorkspaceMethod::InspectWorkspace { .. }
        | WorkspaceMethod::CopyOrigin { .. }
        | WorkspaceMethod::VerifyWorkspace { .. }
        | WorkspaceMethod::FastForwardWorkspace { .. }
        | WorkspaceMethod::RevertMerge { .. }
        | WorkspaceMethod::RefreshWorkspace { .. }
        | WorkspaceMethod::KeepAgentEnvironment { .. }
        | WorkspaceMethod::CreatePendingWorktree { .. }
        | WorkspaceMethod::WorkspaceHook { .. } => None,
    };
    manager
        .coordination
        .ensure_selected_reached(manager, caller, administered(method), Question::Control)
        .await?;
    let repository = match (administered(method), repository) {
        (Some(space), None) => {
            manager
                .coordination
                .space_repository(manager, space)
                .await?
        }
        (_, repository) => repository,
    };
    manager
        .coordination
        .administer(manager, caller, &*method, repository)
        .await?;
    Ok(administered(method))
}

/// Let `caller` adopt or copy a worktree Shoal does not own for the space
/// `method` names, else for its own, which the `admin` permission governs in that
/// space's repository, returning the space its scope must reach.
async fn adopting<'a>(
    manager: &Manager,
    caller: &Caller,
    method: &'a mut WorkspaceMethod,
) -> Result<Option<&'a mut SpaceSelector>> {
    let WorkspaceMethod::AddWorktree { space, .. } = &mut *method else {
        anyhow::bail!("only an added worktree adopts one");
    };
    (manager.coordination)
        .ensure_selected_reached(manager, caller, space.as_mut(), Question::Control)
        .await?;
    let own = match space.as_ref() {
        Some(holder) => (manager.coordination.space_repository(manager, holder)).await?,
        None => manager.coordination.caller_repository(caller).await?,
    };
    let repository = match own {
        Some(own) => Some(own),
        None => target_repository(manager, caller, method).await?,
    };
    (manager.coordination)
        .administer(manager, caller, &*method, repository)
        .await?;
    let WorkspaceMethod::AddWorktree { space, .. } = method else {
        anyhow::bail!("only an added worktree adopts one");
    };
    Ok(space.as_mut())
}

/// The repository a space without one of its own adds the worktree `method`
/// describes in, as spaces chooses it.
async fn target_repository(
    manager: &Manager,
    caller: &Caller,
    method: &WorkspaceMethod,
) -> Result<Option<shoal_ids::repository_ids::RepositoryId>> {
    let WorkspaceMethod::AddWorktree {
        repository,
        directory,
        start,
        ..
    } = method
    else {
        return Ok(None);
    };
    let named = match repository {
        Some(named) => Some(manager.repositories.repository(named.clone()).await?.id),
        None => None,
    };
    let linked = linked_repository(manager, caller, start).await?;
    let sent_from = directory_repository(manager, caller, directory.clone()).await?;
    let candidates = (named, linked, sent_from);
    Ok(shoal_spaces::workspace::added::unowned_repository(
        candidates,
    ))
}

/// The space `method`, which the `admin` permission governs, acts on.
fn administered(method: &mut WorkspaceMethod) -> Option<&mut SpaceSelector> {
    match method {
        WorkspaceMethod::ReopenWorkspace { workspace } => Some(workspace),
        WorkspaceMethod::OpenBranch { .. }
        | WorkspaceMethod::CreateWorkspace { .. }
        | WorkspaceMethod::CreateChild { .. }
        | WorkspaceMethod::AddWorktree { .. }
        | WorkspaceMethod::CreateCommitWorkspace { .. }
        | WorkspaceMethod::OpenPullHead { .. }
        | WorkspaceMethod::AdoptWorkspace { .. }
        | WorkspaceMethod::RenameBranch { .. }
        | WorkspaceMethod::CreateBranch { .. }
        | WorkspaceMethod::UntrackedWorktrees
        | WorkspaceMethod::CheckBaseWorkspace { .. }
        | WorkspaceMethod::SetBaseWorkspace { .. }
        | WorkspaceMethod::InspectWorkspace { .. }
        | WorkspaceMethod::CopyOrigin { .. }
        | WorkspaceMethod::VerifyWorkspace { .. }
        | WorkspaceMethod::FastForwardWorkspace { .. }
        | WorkspaceMethod::RevertMerge { .. }
        | WorkspaceMethod::RefreshWorkspace { .. }
        | WorkspaceMethod::KeepAgentEnvironment { .. }
        | WorkspaceMethod::CreatePendingWorktree { .. }
        | WorkspaceMethod::WorkspaceHook { .. } => None,
    }
}

#[cfg(test)]
mod tests;
