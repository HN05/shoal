//! The worktree a launch's new space asks for: what it is created from, or
//! the existing workspace that has the branch it names, whose own agent
//! starts instead.
use crate::Spaces;
use crate::daemon::Daemon;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

use anyhow::Result;

use super::home::{Reading, Settled, Settling};
use crate::{
    model::{Repository, Workspace},
    start_plan::Creation,
    {scope::Caller, starts::StartIssue},
};

pub mod branch;
pub mod check;
mod copy;
pub mod pulls;
pub(super) mod target;

impl Spaces {
    /// Refuses what only a new workspace takes when the branch an existing
    /// workspace has is named.
    pub(super) async fn settle_workspace(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        reading: Reading,
        caller: &Caller,
    ) -> Result<Settling> {
        let state = self.launch_state(daemon, launch, caller).await?;
        let (mut creation, copied) = self.launch_creation(daemon, launch, caller).await?;
        let reading = (&state, reading.fetches(), caller);
        let target = self.workspace_target(daemon, launch, &mut creation, copied.as_ref(), reading);
        let target = target.await?;
        let selector = (&target.repo.id).into();
        let settled = self.settle_branch(
            daemon,
            &state.workspaces,
            (&selector, &target.repo),
            &mut creation,
        );
        if let Some(workspace) = settled.await? {
            ensure_takes_existing(launch, &creation, &workspace, &caller.space_id)?;
            return Ok(Settling::Existing(Box::new(workspace)));
        }
        // A carried copy without a name of its own takes one after the
        // copied branch, suffixed where it is taken, as a local copy does.
        if let Some(copy) = &launch.carried_copy {
            creation.branch.get_or_insert_with(|| copy.name.clone());
        }
        let issue = match &target.issue {
            Some(issue) => {
                let read = self.launch_issue(daemon, issue, (&target.repo.id, false), caller);
                Some(read.await?)
            }
            None => None,
        };
        let creation =
            self.issue_creation(&state.workspaces, &target.repo, creation, issue.as_ref());
        Ok(Settling::New(Box::new(Settled {
            creation: Some(creation.await?),
            repo: Some(target.repo),
            issue,
        })))
    }

    /// Used when nothing else names a branch.
    async fn issue_creation(
        &self,
        workspaces: &[Workspace],
        repo: &Repository,
        creation: Creation,
        issue: Option<&StartIssue>,
    ) -> Result<Creation> {
        let titled = issue.and_then(|issue| Some((&issue.url, issue.title.as_deref()?)));
        branch::issue_settled(workspaces, repo, creation, titled).await
    }

    /// A copy's repository comes with it.
    async fn launch_creation(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<(Creation, Option<Repository>)> {
        let Some(copied) = self.launch_copy(daemon, launch, caller).await? else {
            return Ok((named_creation(launch, None), None));
        };
        let repository = daemon
            .repositories()
            .repository(crate::repository::Selector::from(copied.repository.clone()))
            .await?;
        Ok((
            named_creation(launch, Some(copied.creation)),
            Some(repository),
        ))
    }
}

/// Its target settles the rest.
fn named_creation(launch: &Launch, copy: Option<crate::start_plan::CopyCreation>) -> Creation {
    Creation {
        path: launch.path.clone(),
        branch: launch.branch.clone(),
        base: launch.base.clone(),
        git_profile: launch.git_profile.clone(),
        options: crate::protocol::CreationOptions {
            labels: launch.labels.clone(),
            name: launch.name.clone(),
            priority: launch.priority,
            skip_setup: launch.skip_setup,
            disposable: launch.disposable,
        },
        copy,
        files: (launch.carried_copy.as_ref()).map(|copy| copy.files.clone()),
        ..Creation::default()
    }
}

/// The first flag only a new workspace takes, which a start into the
/// workspace that has its branch refuses. `issue` and `parent` say whether
/// the launch names its own issue and a parent.
fn new_space_flag(creation: &Creation, issue: bool, parent: bool) -> Option<&'static str> {
    // A copy carried from another machine names its base itself.
    let new_space = [
        (
            "--copy",
            creation.copy.is_some() || creation.files.is_some(),
        ),
        ("--issue", issue),
        ("--label", !creation.options.labels.is_empty()),
        ("--name", creation.options.name.is_some()),
        ("--parent", parent),
        ("--base", creation.base.is_some()),
        ("--path", creation.path.is_some()),
        ("--git-profile", creation.git_profile.is_some()),
        ("--skip-setup", creation.options.skip_setup),
        ("--disposable", creation.options.disposable),
        ("--priority", creation.options.priority.is_some()),
    ];
    (new_space.into_iter())
        .find(|(_, set)| *set)
        .map(|(flag, _)| flag)
}

/// The launch goes into the existing `workspace` that has the branch it
/// names. A parent that is the caller's `own` space is where a new space
/// would go anyway, as a launch another machine forwards names it.
fn ensure_takes_existing(
    launch: &Launch,
    creation: &Creation,
    workspace: &Workspace,
    own: &SpaceId,
) -> Result<()> {
    // The parent of a forked start without a copy is the workspace whose
    // agent it forks, which a start of an existing workspace's worker takes
    // too.
    let forks_parent = launch.fork.is_some() && creation.copy.is_none();
    let other_parent =
        (launch.parent.as_ref()).is_some_and(|parent| parent.given_id() != Some(own));
    let parent = other_parent && !forks_parent;
    let issue = launch.issue.is_some();
    let Some(flag) = new_space_flag(creation, issue, parent) else {
        return Ok(());
    };
    let branch = workspace.branch().map_or("", |branch| branch.as_str());
    anyhow::bail!(
        "{flag} applies to a new workspace, and workspace {} already has branch {branch}; the start goes into it as --in does",
        shoal_selectors::Selector::from(workspace.number)
    )
}

/// As `--in` starts it.
pub(super) fn on_branch(launch: &Launch, workspace: &Workspace) -> Launch {
    Launch {
        target: None,
        repository: None,
        branch: None,
        pr: None,
        parent: None,
        in_workspace: Some(SpaceChoice::Space(SpaceSelector::id(&workspace.id))),
        ..launch.clone()
    }
}

#[cfg(test)]
mod tests;
