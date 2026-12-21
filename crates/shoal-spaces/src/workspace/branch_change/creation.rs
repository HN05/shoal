use super::intent::{BranchIntent, ChangeKind};
use super::{super::super::target_checks, branch_name};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::refusal::{Reason, Refusal};
use crate::{
    forge::{PullRequest, items::reference::ItemInput, numbers::PullNumber},
    git::{self, fork_head::ForkHead},
    model::{Head, MadeFor, Repository, Workspace},
    protocol::ItemContext,
    scope::Caller,
};
use anyhow::{Context, Result, bail, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::{protocol::NewBranch, space_names::SpaceSelector};
use shoal_refs::BranchName;

const OWN_BRANCH: &str =
    "shoal branch create <name> gives the workspace a branch of its own, for a new PR";

impl Spaces {
    /// Creating the branch the workspace is on already, as a retry after an
    /// interrupted creation does, returns it as it is.
    pub async fn create_branch(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        branch: &NewBranch,
        caller_execution: Option<&ExecutionId>,
        caller: &Caller,
    ) -> Result<Workspace> {
        match branch {
            NewBranch::Named(name) => {
                (self.create_own_branch(daemon, selector, name, caller_execution)).await
            }
            NewBranch::PullHead => {
                let workspace = self.settled_workspace(daemon, selector, caller_execution);
                let workspace = workspace.await?;
                if pushes_to_fork_head(&workspace).await? {
                    return Ok(workspace);
                }
                let head = self.fork_head(daemon, &workspace, caller).await?;
                (self.create_pull_head_branch(daemon, selector, head, caller_execution)).await
            }
        }
    }

    /// An interrupted change of its branch is finished first, so a retry
    /// recovers what Git completed without asking the forge anything.
    async fn settled_workspace(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Workspace> {
        let workspace = self.workspace(selector).await?;
        if self.branch_intent(&workspace.id).await?.is_none() {
            return Ok(workspace);
        }
        let (settled, _, _held) = self
            .lock_branch_change(daemon, selector, caller_execution)
            .await?;
        Ok(settled)
    }

    async fn create_own_branch(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        branch: &str,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Workspace> {
        let (workspace, repo, _held) = self
            .lock_branch_change(daemon, selector, caller_execution)
            .await?;
        let name = branch_name(branch)?;
        if workspace.branch() == Some(&name) {
            return Ok(workspace);
        }
        self.verify_creation_source(daemon, &workspace).await?;
        ensure_branch_unused(&repo, &name).await?;
        let create = async {
            git::branch::create_at_head(&workspace.path, &name).await?;
            Ok(())
        };
        let intent = BranchIntent {
            branch: name.clone(),
            kind: ChangeKind::Create,
        };
        self.change_branch(daemon, &workspace, intent, caller_execution, create)
            .await
    }

    /// The branch is configured to push to the fork's head before it is
    /// created, so a creation that Git completed never pushes elsewhere.
    async fn create_pull_head_branch(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        head: PullHeadBranch,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Workspace> {
        let (workspace, repo, _held) = self
            .lock_branch_change(daemon, selector, caller_execution)
            .await?;
        let name = head.branch.clone();
        if pushes_to_fork_head(&workspace).await? {
            return Ok(workspace);
        }
        ensure!(
            pull_head_number(&workspace)? == head.number,
            "workspace {} moved to another PR's head; run shoal branch create --head again",
            workspace.name
        );
        self.verify_creation_source(daemon, &workspace).await?;
        ensure_branch_unused(&repo, &name).await?;
        let create = async {
            git::fork_head::track_fork_head(&workspace.path, &name, &head.fork).await?;
            git::branch::create_at_head(&workspace.path, &name).await?;
            Ok(())
        };
        let intent = BranchIntent {
            branch: name.clone(),
            kind: ChangeKind::PullHead,
        };
        self.change_branch(daemon, &workspace, intent, caller_execution, create)
            .await
    }

    /// Read from the forge before any gate is held.
    async fn fork_head(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        caller: &Caller,
    ) -> Result<PullHeadBranch> {
        let number = pull_head_number(workspace)?;
        let context = ItemContext::space(SpaceSelector::id(&workspace.id));
        let pull = ItemInput::Number(number.get());
        let pull = daemon.items().pull_request(&context, &pull, caller).await?;
        let branch = BranchName::from(git::fork_head::remote_name(number));
        let commit = (workspace.at())
            .map(|at| at.commit.clone())
            .context("workspace records no starting commit")?;
        Ok(PullHeadBranch {
            number,
            fork: fork_head(&pull, &branch, commit)?,
            branch,
        })
    }

    async fn verify_creation_source(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<()> {
        if let Head::Branch(current) = &workspace.head
            && !pushes_to_fork_head(workspace).await?
        {
            bail!(
                "workspace {} has the branch {current}; shoal branch create gives a branch to a workspace at a commit, or to one whose branch pushes to a fork PR's head",
                workspace.name
            );
        }
        target_checks::ready(workspace, workspace.state).require()?;
        self.verify_worktree(daemon, workspace).await?;
        let checked_out = git::checked_out_branch(&workspace.path).await?;
        if let Some(checked_out) = checked_out.filter(|branch| workspace.branch() != Some(branch)) {
            bail!(
                "the worktree has the branch {checked_out} checked out, which Shoal does not record; run git switch --detach there, then retry"
            );
        }
        Ok(())
    }
}

async fn pushes_to_fork_head(workspace: &Workspace) -> Result<bool> {
    Ok(git::fork_head::pull_pushed_to(workspace).await?.is_some())
}

struct PullHeadBranch {
    number: PullNumber,
    branch: BranchName,
    fork: ForkHead,
}

fn pull_head_number(workspace: &Workspace) -> Result<PullNumber> {
    match workspace.at().and_then(|at| at.made_for.as_ref()) {
        Some(MadeFor::Pr(number))
            if workspace
                .links
                .prs
                .iter()
                .any(|pr| pr.url.pull().ok() == Some(*number)) =>
        {
            Ok(*number)
        }
        Some(MadeFor::Pr(number)) => bail!(
            "pr{number} is not assigned to workspace {}; shoal link pr{number} assigned assigns it",
            workspace.name
        ),
        _ => bail!(
            "workspace {} is not at a fork PR's head; shoal branch create --head pushes to one",
            workspace.name
        ),
    }
}

/// The fork's head branch takes pushes from the base repository's maintainers
/// only where the PR allows them.
fn fork_head(
    pull: &PullRequest,
    branch: &BranchName,
    commit: shoal_refs::CommitId,
) -> Result<ForkHead> {
    let pr = pull.number.selector();
    ensure!(
        pull.fork,
        "{pr}'s head is a branch of this repository; shoal start opens it"
    );
    let repository = (pull.head_repository.as_deref())
        .with_context(|| format!("{pr}'s fork was deleted; {OWN_BRANCH}"))?;
    match pull.maintainer_edits {
        Some(true) => {}
        Some(false) => {
            bail!("{pr} does not allow maintainers to push to its head; {OWN_BRANCH}")
        }
        None => bail!(
            "the forge has no setting that lets maintainers push to a fork PR's head; {OWN_BRANCH}"
        ),
    }
    Ok(ForkHead {
        remote: branch.to_string(),
        url: pull.url.repository().sibling(repository).git_url(),
        branch: pull.head.clone(),
        commit,
    })
}

/// The new branch then pushes to a branch of its own.
async fn ensure_branch_unused(repo: &Repository, name: &BranchName) -> Result<()> {
    ensure!(
        !git::branch::names_in_use(&repo.path).await?.contains(name),
        Refusal::new(
            Reason::NameTaken,
            format!("a local or remote branch is already named {name}")
        )
    );
    Ok(())
}

#[cfg(test)]
mod tests;
