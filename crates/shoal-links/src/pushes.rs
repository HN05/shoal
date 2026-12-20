use std::collections::BTreeSet;

use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use shoal_daemon_base::{alerts::AlertKind, callers::Caller, claims::Claim, log};
use shoal_git as git;
use shoal_protocol::{
    agent::Agent,
    approvals::{ApprovalRequest, DecisionStatus, PushSpecification, Specification, Target},
    config::permissions::{Permission, Pushes},
    links::{Proposed, PushOutcome},
    model::Workspace,
    space_names::SpaceSelector,
};
use shoal_refs::CommitId;

use crate::{
    Links,
    actions::proposer,
    daemon::{Daemon, ProposalKind},
    proposals::proposal,
    pull_head::pushed_branch,
};

fn denied(push: Permission<Pushes>) -> anyhow::Error {
    anyhow!(
        "agents cannot push to this repository's remotes: {}; ask the user to push",
        push.cited("push")
    )
}

impl Links {
    pub async fn branch_push_held(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        caller: &Caller,
    ) -> Result<bool> {
        let pushes = self.caller_pushes(daemon, workspace, caller).await?;
        if pushes.value == Pushes::Direct {
            return Ok(false);
        }
        let push = branch_push(workspace, None).await?;
        let url = push.url.as_deref();
        let pushed = git::pushed_commit(&workspace.path, &push.remote, url, &push.destination);
        let pushed = pushed.await?;
        if pushed.as_ref().map(CommitId::as_str) == push.commit.as_ref().map(CommitId::as_str) {
            return Ok(false);
        }
        if pushes.value == Pushes::Deny {
            return Err(denied(pushes));
        }
        Ok(true)
    }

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

    /// The push lands whatever happens to the request, and its end decides it.
    pub fn ensure_not_pushing(self: &Arc<Self>, request: &ApprovalRequest) -> Result<()> {
        let state = self.store.state();
        if crate::approved_push::operation::of_approval(&state, &request.key)?.is_some() {
            bail!(
                "approval request {} is pushing; wait for the push to end",
                request.number.approval()
            );
        }
        Ok(())
    }

    /// The keys of the approval requests whose push a record carries out.
    pub fn recorded_push_approvals(&self) -> Result<BTreeSet<String>> {
        crate::approved_push::operation::approvals(&self.store.state())
    }

    /// The caller holds the workspace's item claim, under which approved
    /// pushes start.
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

    pub(crate) async fn outdate_push(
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
}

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

pub(crate) async fn push_current(workspace: &Workspace, request: &ApprovalRequest) -> Result<bool> {
    let Some(push) = request.pending_push() else {
        return Ok(false);
    };
    let Some(branch) = workspace.branch() else {
        return Ok(false);
    };
    if push.source.as_ref().is_some_and(|source| source != branch) {
        return Ok(false);
    }
    let pushed = pushed_branch(workspace).await?;
    if let Some(pull) = request.proposed_pull()
        && pull.pull.head != pushed
    {
        return Ok(false);
    }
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

pub(crate) fn published_head(push: &PushSpecification) -> Option<&CommitId> {
    push.commit.as_ref().filter(|_| push.source.is_some())
}

pub(crate) async fn track_pushed_branch(workspace: &Workspace, push: &PushSpecification) {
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
