//! Opening or proposing a workspace's PR, behind the review a new PR waits
//! for.
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_forge::{
    conventions,
    items::{attach::AttachRequests, create::CreateRequests, item::ItemRequests},
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        create::{NewPull, PullOptions},
        item::Opened,
        link::ItemKind,
    },
};
use shoal_protocol::{
    config::permissions::{Opening, PermissionKey},
    links::OpenOutcome,
    model::Workspace,
    space_names::SpaceSelector,
};
use shoal_store::operations::OperationId;

use super::{OpenOutcomeExt, proposer};
use crate::pull_head::{PullHead, ensure_branch_head, pull_head};
use crate::pull_opening::PostedPull;
use crate::{Links, daemon::Daemon};

impl Links {
    pub async fn check_open_pull(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        labels: &[String],
        caller: &Caller,
    ) -> Result<bool> {
        let workspace = daemon.spaces().workspace(selector).await?;
        let check = self.pull_checks(daemon, &workspace, caller).await?;
        check
            .before_push(daemon, &workspace, labels, caller)
            .await?;
        Ok(check.held)
    }

    async fn pull_checks(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        caller: &Caller,
    ) -> Result<PullChecks> {
        let branch = workspace.require_branch("shoal pr open")?;
        daemon.spaces().verify_worktree(workspace).await?;
        let head = shoal_daemon_base::workspace_heads::current_head(workspace).await?;
        anyhow::ensure!(
            workspace.state.accepts_links(),
            "workspace cannot accept a PR in its current state"
        );
        let held = self.branch_push_held(daemon, workspace, caller).await?;
        let settings = daemon.settings().workspace_settings(workspace).await?;
        let (forge, account) = self.workspace_forge_account(workspace).await?;
        let pushed = pull_head(&workspace.path, branch, &forge).await?;
        Ok(PullChecks {
            head,
            held,
            forge,
            account,
            pushed,
            required: settings.pr.required_labels.clone(),
            draft: settings.pr.draft,
        })
    }

    pub async fn open_pull(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        options: PullOptions,
        push_held: bool,
        opening: Option<OperationId>,
        caller: &Caller,
    ) -> Result<OpenOutcome> {
        let proposer = proposer(daemon, caller).await;
        // Cleanup claims the workspace's items, so it cannot remove the
        // workspace between opening the PR and linking it.
        let (workspace, _claim) = self.claim_workspace_items(daemon, selector).await?;
        let check = self.pull_checks(daemon, &workspace, caller).await?;
        let (opening, posted) = self.carried_opening(opening, &workspace.id)?;
        let plan = match (opening, posted) {
            (Some(opening), Some(posted)) => PullPlan::Finish {
                opening,
                posted: Box::new(posted),
            },
            _ => {
                let labels = &options.labels;
                (check.plan(daemon, &workspace, labels, push_held, caller)).await?
            }
        };
        let push = if push_held {
            Some(crate::pushes::branch_push(&workspace, proposer.agent.clone()).await?)
        } else {
            None
        };
        let PullChecks {
            head,
            forge,
            account,
            pushed,
            required,
            draft,
            ..
        } = check;
        let (item, body, unfinished) = match plan {
            PullPlan::Link(number) => {
                let item = forge.read(&account, ItemKind::Pr, number).await?.item;
                // The PR is linked now; approving the push updates it.
                if let Some(push) = push {
                    self.link_open_pull(daemon, &workspace, &item).await?;
                    self.ensure_workspace_not_pushing(&workspace).await?;
                    let proposed = self.propose_push(daemon, &workspace, push).await?;
                    return Ok(OpenOutcome::Proposed(proposed));
                }
                (item, None, None)
            }
            PullPlan::New { propose } => {
                let pull = new_pull(&workspace, pushed, &forge, &account, options, draft).await?;
                if propose {
                    forge.check_uploads(&account, &pull.attachments).await?;
                    self.ensure_workspace_not_pushing(&workspace).await?;
                    let proposed = self
                        .propose_pull(daemon, &workspace, pull, head, push, proposer)
                        .await?;
                    return Ok(OpenOutcome::Proposed(proposed));
                }
                let created = (self.create_pull(&forge, &account, &pull, opening)).await?;
                (created.item, Some(pull.body), created.unfinished)
            }
            PullPlan::Finish { opening, posted } => {
                let body = posted.body.clone();
                let resumed = self.resume_posted_pull(&forge, &account, opening, *posted);
                let created = resumed.await?;
                (created.item, Some(body), created.unfinished)
            }
        };
        let created = body.is_some();
        let (linked, warning) = if created {
            ensure_branch_head(&workspace, &item).await?;
            (self.keep_created(
                daemon,
                &workspace.id,
                ItemKind::Pr,
                &item,
                true,
                caller.actor(),
            ))
            .await?
        } else {
            self.link_open_pull(daemon, &workspace, &item).await?;
            (true, Vec::new())
        };
        // Shoal pushed the branch before this request.
        self.post_pushed_statuses(daemon, &workspace, &head).await;
        let checked = conventions::warnings(
            &forge,
            &account,
            &workspace.path,
            &item,
            body.as_deref(),
            &required,
        )
        .await;
        Ok(OpenOutcome::opened(Opened {
            item,
            created,
            linked,
            warnings: warning
                .into_iter()
                .chain(unfinished)
                .chain(checked)
                .collect(),
            blockers: Vec::new(),
        }))
    }
}

struct PullChecks {
    head: shoal_refs::CommitId,
    held: bool,
    forge: ForgeRepo,
    account: Account,
    pushed: PullHead,
    required: Vec<String>,
    draft: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum PullPlan {
    Link(u64),
    New {
        propose: bool,
    },
    /// An earlier attempt at the PR opening `opening` posted the PR.
    Finish {
        opening: OperationId,
        posted: Box<PostedPull>,
    },
}

impl PullChecks {
    async fn plan(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        labels: &[String],
        push_held: bool,
        caller: &Caller,
    ) -> Result<PullPlan> {
        anyhow::ensure!(
            self.held == push_held,
            "the push requirement changed; run shoal pr open again"
        );
        if let Some(number) = self.existing().await? {
            return Ok(PullPlan::Link(number));
        }
        let permission = self
            .new_pull_permission(daemon, workspace, labels, caller)
            .await?;
        Ok(PullPlan::New {
            propose: permission != Opening::Direct || self.held,
        })
    }

    async fn existing(&self) -> Result<Option<u64>> {
        self.forge
            .open_pull_for(
                &self.account,
                &self.pushed.branch,
                self.pushed.repository.as_deref(),
            )
            .await
    }

    async fn before_push(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        labels: &[String],
        caller: &Caller,
    ) -> Result<()> {
        if let Err(refusal) = self
            .new_pull_permission(daemon, workspace, labels, caller)
            .await
            && self.existing().await?.is_none()
        {
            return Err(refusal);
        }
        Ok(())
    }

    async fn new_pull_permission(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        labels: &[String],
        caller: &Caller,
    ) -> Result<Opening> {
        daemon
            .reviews()
            .require_pr_review(workspace, &self.head, caller)
            .await?;
        conventions::require(
            &self.forge,
            &self.account,
            ItemKind::Pr,
            &self.required,
            labels,
        )
        .await?;
        let permissions = daemon
            .permissions()
            .caller_permissions(caller, Some(workspace.repository_id()))
            .await?;
        permissions
            .pr_open
            .opening(PermissionKey::PrOpen, "open PRs")
    }
}

/// A PR from `head` with what the caller left unset filled in: the title
/// from the first linked issue, then the last commit; a reference to the PR the branch builds on and a
/// closing reference to each linked issue; the base
/// workspace's branch, then the default branch; draft state from
/// `default_draft`.
async fn new_pull(
    workspace: &Workspace,
    head: PullHead,
    forge: &ForgeRepo,
    account: &Account,
    options: PullOptions,
    default_draft: bool,
) -> Result<NewPull> {
    let issues = (workspace.links.issues.iter())
        .map(|linked| {
            linked.url.belongs_to(forge)?;
            linked.url.issue()
        })
        .collect::<Result<Vec<_>>>()?;
    let linked_title = (workspace.links.issue()).and_then(|linked| linked.title.clone());
    let title = match (options.title, linked_title, issues.first()) {
        (Some(title), _, _) => title,
        (None, Some(title), _) => title,
        (None, None, Some(number)) => {
            forge
                .read(account, ItemKind::Issue, number.get())
                .await?
                .item
                .title
        }
        (None, None, None) => shoal_git::latest_subject(&workspace.path)
            .await?
            .trim()
            .to_owned(),
    };
    let base_branch =
        (workspace.base_worktree.as_ref()).and_then(|base| base.worktree.branch.clone());
    let base = match (options.base, base_branch) {
        (Some(base), _) => base,
        (None, Some(branch)) => branch,
        (None, None) => {
            shoal_git::default_branch::resolve(
                &workspace.path,
                shoal_git::default_branch::DefaultBranchLookup::Discover,
            )
            .await?
        }
    };
    Ok(NewPull {
        title,
        body: conventions::pull_description(options.body, workspace.builds_on, &issues),
        head: head.branch,
        head_repository: head.repository,
        base,
        draft: options.draft.unwrap_or(default_draft),
        labels: options.labels,
        reviewers: options.reviewers,
        assignees: options.assignees,
        milestone: options.milestone,
        attachments: options.attachments,
    })
}

#[cfg(test)]
mod tests;
