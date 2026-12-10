//! Pushes that a space's `push` permission holds back for approval, and
//! running the approved ones.
use std::collections::BTreeMap;

use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail, ensure};
use shoal_daemon_base::{
    alerts::{About, AlertKind},
    callers::Caller,
    claims::Claim,
    log,
};
use shoal_git as git;
use shoal_protocol::{
    agent::Agent,
    approvals::{
        ApprovalRequest, DecisionStatus, ProposalDecision, PushSpecification, Specification, Target,
    },
    config::permissions::{Permission, Pushes},
    links::{Proposed, PushOutcome},
    model::Workspace,
    protocol::operations::OperationSpec,
    space_names::SpaceSelector,
    time::UnixTime,
};
use shoal_refs::CommitId;

use crate::{
    Links,
    actions::{Proposer, proposer},
    daemon::{Daemon, ProposalKind},
    proposals::proposal,
    pull_head::pushed_branch,
    space::LinkSpace,
};

/// Why a scoped push is refused under a `push` permission of `"deny"`.
fn denied(push: Permission<Pushes>) -> anyhow::Error {
    anyhow!(
        "agents cannot push to this repository's remotes: {}; ask the user to push",
        push.cited("push")
    )
}

impl Links {
    /// Whether the push of the workspace's branch that `shoal pr open` runs
    /// waits for approval: one from a scoped caller whose `push` permission
    /// is `"propose"` or `"gate"`, unless the remote has the branch's commit
    /// already. `"deny"` refuses it.
    pub async fn branch_push_held(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        caller: &Caller,
    ) -> Result<bool> {
        let workspace = daemon.spaces().workspace(selector).await?;
        let pushes = self.caller_pushes(daemon, &workspace, caller).await?;
        if pushes.value == Pushes::Direct {
            return Ok(false);
        }
        let push = branch_push(&workspace, None).await?;
        let destination = push.short_destination().into();
        let pushed = git::pushed_commit(&workspace.path, &push.remote, &destination).await?;
        if pushed.as_ref().map(CommitId::as_str) == push.commit.as_ref().map(CommitId::as_str) {
            return Ok(false);
        }
        if pushes.value == Pushes::Deny {
            return Err(denied(pushes));
        }
        Ok(true)
    }

    /// The `push` permission `caller` pushes from the workspace under.
    pub(crate) async fn caller_pushes(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        caller: &Caller,
    ) -> Result<Permission<Pushes>> {
        let permissions = daemon
            .permissions()
            .caller_permissions(caller, Some(workspace.repository_id()))
            .await?;
        Ok(permissions.push)
    }

    /// The push of the workspace's branch that `shoal pr open` from
    /// `caller` left to approval, which its `push` permission must still
    /// hold back.
    pub async fn held_push(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        proposer: &Proposer,
        caller: &Caller,
    ) -> Result<PushSpecification> {
        anyhow::ensure!(
            matches!(
                self.caller_pushes(daemon, workspace, caller).await?.value,
                Pushes::Propose | Pushes::Gate
            ),
            "the push permission no longer holds back this push; run shoal pr open again"
        );
        branch_push(workspace, proposer.agent.clone()).await
    }

    /// Let `push` from the workspace go ahead, or record it for the user's
    /// approval.
    pub async fn request_push(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        push: PushSpecification,
        caller: &Caller,
    ) -> Result<PushOutcome> {
        let (workspace, _claim) = self.claim_workspace_items(daemon, selector).await?;
        let pushes = self.caller_pushes(daemon, &workspace, caller).await?;
        match pushes.value {
            Pushes::Direct => return Ok(PushOutcome::Direct),
            Pushes::Deny => return Err(denied(pushes)),
            Pushes::Propose | Pushes::Gate => {}
        }
        self.ensure_workspace_not_pushing(&workspace).await?;
        anyhow::ensure!(
            push.destination.starts_with("refs/"),
            "a push names the full ref it updates, not {}",
            push.destination
        );
        let agent = proposer(daemon, caller).await.agent;
        // Only a push of the branch the workspace has now binds to it.
        let source = push
            .source
            .filter(|source| workspace.branch() == Some(source));
        let push = PushSpecification {
            agent,
            source,
            ..push
        };
        Ok(PushOutcome::Proposed(
            self.propose_push(daemon, &workspace, push).await?,
        ))
    }

    /// Refuse to decide, withdraw or replace `request` while the push its
    /// approval started runs: the push lands whatever happens to the
    /// request, and its end decides it.
    pub fn ensure_not_pushing(self: &Arc<Self>, request: &ApprovalRequest) -> Result<()> {
        if let Some(operation) = &request.operation
            && self.operations.runs(operation)
        {
            bail!(
                "approval request {} is pushing; wait for the push to end",
                request.number.approval()
            );
        }
        Ok(())
    }

    /// Refuse a new proposal from the workspace, which could replace a
    /// request whose push runs. The caller holds the workspace's item claim,
    /// under which approved pushes start.
    pub async fn ensure_workspace_not_pushing(
        self: &Arc<Self>,
        workspace: &Workspace,
    ) -> Result<()> {
        let requests = self.approval_requests(Some(&workspace.id)).await?;
        requests
            .iter()
            .filter(|request| {
                request.space_id == workspace.id && request.status == DecisionStatus::Pending
            })
            .try_for_each(|request| self.ensure_not_pushing(request))
    }

    pub async fn propose_push(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        push: PushSpecification,
    ) -> Result<Proposed> {
        let name = push.request_name();
        let reason = fork_head_reason(workspace, &push).await;
        let request = ApprovalRequest {
            reason,
            ..proposal(
                &workspace.id,
                Target::Push,
                &name,
                Specification::Push(push),
            )
        };
        let files = self.gates.lock_proposal_files().await;
        self.record_proposal(daemon, request, ProposalKind::Push, files)
            .await
    }

    /// Approve a request that pushes: start the operation that runs the
    /// push in `env`, which decides the request once it is done. The request
    /// stays pending meanwhile, with the user's edits kept. A branch that
    /// moved since the request outdates it instead, and an exit that waits
    /// for the work it would cut off refuses it, keeping it pending.
    pub(crate) async fn start_approved_push(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        mut request: ApprovalRequest,
        workspace: Option<&Workspace>,
        decision: &ProposalDecision,
        env: Option<BTreeMap<String, String>>,
    ) -> Result<ApprovalRequest> {
        self.gates.admit()?;
        let workspace = workspace.context("the workspace that asked for the push is gone")?;
        daemon.spaces().verify_worktree(workspace).await?;
        if !push_current(workspace, &request).await? {
            return Err(self.outdate_push(daemon, &request).await);
        }
        request.edit(decision);
        let push = request
            .pending_push()
            .context("the approval request has no push")?
            .clone();
        let spec = OperationSpec::Push {
            workspace: SpaceSelector::id(&workspace.id),
            approval: request.key.clone(),
            push,
        };
        let operation = (self.operations).spawn(workspace.id.clone(), spec, env, Caller::root());
        request.start_push(operation.await?);
        self.save_proposal(request.clone()).await?;
        Ok(request)
    }

    /// Outdate a request whose branch moved since it was requested and tell
    /// the agent to ask again; the error refuses the approval.
    async fn outdate_push(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        request: &ApprovalRequest,
    ) -> anyhow::Error {
        if request.target == Target::PrOpen {
            return match self.outdate_pull(daemon, request).await {
                Ok(moved) => moved.into(),
                Err(error) => error,
            };
        }
        if let Err(error) = self.retire_approval(request.key.clone()).await {
            return error;
        }
        let message = format!(
            "Approval {} to {} is outdated: the branch moved. Push again to request the current commit.",
            request.number.approval(),
            request.subject()
        );
        daemon
            .alerts()
            .tell_space(&request.space_id, AlertKind::ApprovalDecided, message)
            .await;
        anyhow!(
            "approval request {} is outdated: the branch moved since it was requested; the agent was told to push again",
            request.number.approval()
        )
    }

    /// The push that approval `key` started in `operation` has ended: a
    /// failed one leaves the request pending and tells the user, a done one
    /// decides it, opening the PR it proposed. Only the push the request
    /// names decides it: one a restarted daemon lost track of, whose request
    /// was approved again since, ends without it.
    pub async fn finish_approved_push(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        key: &str,
        operation: &str,
        failure: Option<String>,
    ) -> Result<ApprovalRequest> {
        let owner = self
            .approval_by_key(key)
            .await?
            .context("the approval request no longer exists")?
            .space_id;
        let _claim = self.claims.space_items([owner]).await?;
        let request = self
            .approval_by_key(key)
            .await?
            .filter(|request| request.status == DecisionStatus::Pending)
            .context("the approval request was decided meanwhile")?;
        ensure!(
            request.operation.as_deref() == Some(operation),
            "approval request {} no longer waits for push {operation}",
            request.number.approval()
        );
        let finished = match failure {
            Some(failure) => Err(anyhow!(
                "the push failed: {failure}{}",
                refused_hint(daemon, &request).await
            )),
            None => self.decide_pushed(daemon, request.clone()).await,
        };
        if let Err(error) = &finished {
            self.release_push_operation(key).await?;
            let message = format!(
                "approval {}: {}: {error:#}; approve it again to retry",
                request.number.approval(),
                request.subject()
            );
            daemon
                .alerts()
                .notify_about(
                    About {
                        name: request.space.clone(),
                        id: Some(request.space_id.clone()),
                        subject: None,
                    },
                    AlertKind::PushFailed,
                    message,
                )
                .await;
        }
        finished
    }

    /// Forget the ended push of request `key`, which waits for another
    /// approval while still pending.
    async fn release_push_operation(self: &Arc<Self>, key: &str) -> Result<()> {
        let pending = self
            .approval_by_key(key)
            .await?
            .filter(|request| request.status == DecisionStatus::Pending);
        if let Some(mut request) = pending {
            request.operation = None;
            self.save_proposal(request).await?;
        }
        Ok(())
    }

    /// Decide the request whose push is done: open the PR a proposal held
    /// back, or approve the push, then forget the request and tell the agent.
    async fn decide_pushed(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        mut request: ApprovalRequest,
    ) -> Result<ApprovalRequest> {
        request.operation = None;
        let workspace = daemon
            .spaces()
            .find_space(&request.space_id)
            .await?
            .and_then(|space| space.into_workspace().ok())
            .context("the workspace that asked for the push is gone")?;
        if let Some(push) = request.pending_push() {
            track_pushed_branch(&workspace, push).await;
            if let Some(head) = published_head(push) {
                self.post_pushed_review_status(daemon, &workspace, head)
                    .await;
            }
        }
        let workspace = LinkSpace::from(workspace);
        let (request, message) = match request.target {
            Target::PrOpen => {
                let decision = ProposalDecision::default();
                self.approve_proposal(daemon, request, Some(&workspace), &decision)
                    .await?
            }
            _ => {
                request.status = DecisionStatus::Approved;
                request.decided_at = Some(UnixTime::now());
                let message = format!(
                    "Approval {} to {} was approved: Shoal pushed it.",
                    request.number.approval(),
                    request.subject()
                );
                (request, message)
            }
        };
        self.conclude_proposal(daemon, &request, Some(&workspace), message)
            .await?;
        Ok(request)
    }
}

/// The push of the workspace branch's current commit to where plain `git
/// push` sends it, as `shoal pr open` runs it.
pub async fn branch_push(workspace: &Workspace, agent: Option<Agent>) -> Result<PushSpecification> {
    let branch = workspace.require_branch("pushing")?;
    let target = git::push_target(&workspace.path, branch).await?;
    Ok(PushSpecification {
        remote: target.remote,
        url: None,
        destination: git::local_ref(&target.branch),
        commit: Some(shoal_daemon_base::workspace_heads::current_head(workspace).await?),
        replaces: None,
        source: Some(branch.clone()),
        agent,
    })
}

/// Where a push to the head of the fork's PR that the workspace's branch
/// pushes to goes, which its request names besides the remote and ref: one
/// to that remote and that head branch; empty for any other push.
async fn fork_head_reason(workspace: &Workspace, push: &PushSpecification) -> String {
    let Ok(Some(pull)) = git::fork_head::pull_pushed_to(workspace).await else {
        return String::new();
    };
    let Some(branch) = workspace.branch() else {
        return String::new();
    };
    let target = git::push_target(&workspace.path, branch).await;
    let to_head = |target: git::PushTarget| {
        target.remote == push.remote && git::local_ref(&target.branch) == push.destination
    };
    if !target.ok().is_some_and(to_head) {
        return String::new();
    }
    let urls = git::remote_push_urls(&workspace.path, &push.remote).await;
    match urls.ok().and_then(|urls| urls.into_iter().next()) {
        Some(url) => format!("updates {}'s head in its fork at {url}", pull.selector()),
        None => String::new(),
    }
}

/// What a failed push of `request` adds to its reason when its workspace's
/// branch pushes to a fork PR's head: how its agent goes on.
async fn refused_hint(daemon: &dyn Daemon, request: &ApprovalRequest) -> String {
    let selector = SpaceSelector::id(&request.space_id);
    let Ok(workspace) = daemon.spaces().workspace(&selector).await else {
        return String::new();
    };
    match git::fork_head::pull_pushed_to(&workspace).await {
        Ok(Some(pull)) => format!("; {}", git::fork_head::refused_push_hint(pull)),
        _ => String::new(),
    }
}

/// Whether the request still pushes what the workspace has: a push of its
/// branch, under its own name or where its remote maps it, or a PR from
/// it, needs the branch at the requested commit.
async fn push_current(workspace: &Workspace, request: &ApprovalRequest) -> Result<bool> {
    let Some(push) = request.pending_push() else {
        return Ok(false);
    };
    let Some(branch) = workspace.branch() else {
        return Ok(false);
    };
    // A push of the branch the workspace had then needs that branch still.
    if push.source.as_ref().is_some_and(|source| source != branch) {
        return Ok(false);
    }
    let pushed = pushed_branch(workspace).await?;
    if let Some(pull) = request.proposed_pull()
        && pull.pull.head != pushed
    {
        return Ok(false);
    }
    // A push of the branch goes under the name its remote maps it to, or
    // under its own when named so explicitly.
    let of_branch = push.source.is_some()
        || [&pushed, branch]
            .map(git::local_ref)
            .contains(&push.destination);
    match &push.commit {
        Some(commit) if of_branch => {
            Ok(shoal_daemon_base::workspace_heads::current_head(workspace).await? == *commit)
        }
        _ => Ok(true),
    }
}

/// The commit `push` published as the workspace's branch, if it did.
fn published_head(push: &PushSpecification) -> Option<&CommitId> {
    push.commit.as_ref().filter(|_| push.source.is_some())
}

/// Make the remote branch the approved push created the workspace branch's
/// upstream, as `git push --set-upstream` would have, when it has none.
/// Failure only logs; the push is done.
async fn track_pushed_branch(workspace: &Workspace, push: &PushSpecification) {
    let Some(branch) = workspace.branch() else {
        return;
    };
    let tracked = async {
        if push.commit.is_none()
            || push.destination != git::local_ref(&pushed_branch(workspace).await?)
        {
            return Ok(());
        }
        git::track_pushed_branch(&workspace.path, branch, &push.remote, &push.destination).await
    };
    if let Err(error) = tracked.await {
        log!("upstream of {branch} not set: {error:#}");
    }
}

impl Links {
    /// The workspace `selector` names, read again once its item claim is held.
    pub(crate) async fn claim_workspace_items(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<(Workspace, Claim)> {
        let id = daemon.spaces().workspace(selector).await?.id;
        let guard = self.claims.space_items([&id]).await?;
        Ok((daemon.spaces().workspace_by_id(&id).await?, guard))
    }
}

#[cfg(test)]
mod tests;
