use std::sync::Arc;

use anyhow::{Context, Result};
use shoal_daemon_base::log;
use shoal_forge::{items::create::CreateRequests, transport::account::Account};
use shoal_forge_types::{
    ForgeRepo,
    items::{create::NewIssue, item::Item, link::ItemKind},
};
use shoal_protocol::{
    approvals::{ApprovalRequest, ISSUE, IssueSpecification, ProposedAt, Specification, Target},
    links::Proposed,
    model::Actor,
};

use super::{comment, proposal};
use crate::{
    Links,
    actions::Proposer,
    daemon::{Daemon, ProposalKind},
    space::LinkSpace,
};

impl Links {
    /// Record `issue` for the user's approval instead of opening it, in the
    /// repository at the URL `repository` when it is not the space's.
    pub async fn propose_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        mut issue: NewIssue,
        repository: Option<String>,
        link: bool,
        proposer: Proposer,
    ) -> Result<Proposed> {
        let (id, home) = (&space.id, space.repository_id());
        let files = self.gates.lock_proposal_files().await;
        self.keep_attachments(daemon, id, home, &mut issue.body, &mut issue.attachments)
            .await?;
        let specification = Specification::Issue(IssueSpecification {
            issue,
            repository,
            link,
            blockers: Vec::new(),
            workspace: proposed_from(space).await?,
            agent: proposer.agent,
            duplicates: Vec::new(),
            follow_up: None,
        });
        let mut request = proposal(&space.id, Target::IssueOpen, ISSUE, specification);
        // A chat without a repository proposes it for the one it acts in.
        request.repository_id = Some(space.repository_id().to_owned());
        self.record_proposal(daemon, request, ProposalKind::Issue, files)
            .await
    }

    /// Open the proposed issue as the agent account, through the space while
    /// it exists and otherwise through the repository, and post the findings
    /// of its duplicates. The request keeps the issue once it is
    /// posted and the work left after it, so approving again after a failure
    /// finishes that work instead of opening another issue. Returns the issue
    /// and whether it was linked.
    pub(super) async fn open_proposed_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        request: &mut ApprovalRequest,
        space: Option<&LinkSpace>,
    ) -> Result<(Item, bool)> {
        let (forge, account) = self.proposal_forge_account(daemon, request, space).await?;
        let linked = match request.url {
            Some(_) => false,
            None => {
                self.post_proposed_issue(daemon, request, space, &forge, &account)
                    .await?
            }
        };
        let item = self
            .finish_proposed(request, &forge, &account, ItemKind::Issue)
            .await?;
        self.post_findings(daemon, request, space, &forge, &account, &item)
            .await?;
        Ok((item, linked))
    }

    /// Post the issue, keep its URL and the edit that finishes it on the
    /// request, and record it as the space's. Returns whether it was linked.
    async fn post_proposed_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        request: &mut ApprovalRequest,
        space: Option<&LinkSpace>,
        forge: &ForgeRepo,
        account: &Account,
    ) -> Result<bool> {
        let proposed = request
            .proposed_issue()
            .context("the issue proposal has no issue")?
            .clone();
        let (item, follow_up) = forge.post_issue(account, &proposed.issue).await?;
        self.keep_posted(request, &item.url, follow_up).await?;
        Ok(self
            .record_proposed_issue(daemon, space, proposed.link, &item)
            .await)
    }

    /// Comment the findings of the issue's duplicates, forgetting each once
    /// it is posted.
    async fn post_findings(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        request: &mut ApprovalRequest,
        space: Option<&LinkSpace>,
        forge: &ForgeRepo,
        account: &Account,
        item: &Item,
    ) -> Result<()> {
        let target = crate::actions::Target {
            kind: ItemKind::Issue,
            number: item.number,
            url: item.url.to_string(),
        };
        while let Some(finding) = request.findings().first().cloned() {
            let unfinished = self
                .comment_as_proposer(daemon, space, forge, account, &target, comment(finding))
                .await
                .with_context(|| {
                    format!(
                        "{} was opened, but adding a duplicate failed; approve again to retry",
                        item.url
                    )
                })?;
            request.warnings.extend(unfinished);
            request.finding_posted();
            self.save_proposal(request.clone()).await?;
        }
        Ok(())
    }

    /// Record the opened issue as the space's and assign it when it was
    /// proposed with `link`. The issue exists, so a failure only logs.
    /// Returns whether it was linked.
    async fn record_proposed_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: Option<&LinkSpace>,
        link: bool,
        item: &Item,
    ) -> bool {
        // A chat without a repository records no items.
        let Some(space) = space.filter(|space| space.keeps_links()) else {
            return false;
        };
        // Only a scoped caller proposes, and it acts as the agent account.
        let recorded = async {
            self.keep_created(daemon, &space.id, ItemKind::Issue, item, link, Actor::Agent)
                .await
        };
        match recorded.await {
            Ok((linked, _)) => linked,
            Err(error) => {
                log!("proposed issue not recorded: {error:#}");
                false
            }
        }
    }
}

/// The branch and commit a space proposes an issue from: a workspace's; a
/// chat works on neither.
async fn proposed_from(space: &LinkSpace) -> Result<Option<ProposedAt>> {
    let Some(workspace) = space.worktree() else {
        return Ok(None);
    };
    let commit = shoal_git::revision(&workspace.path, "HEAD", shoal_git::run).await?;
    Ok(Some(ProposedAt {
        branch: workspace.branch().cloned(),
        commit: commit.trim().into(),
    }))
}
