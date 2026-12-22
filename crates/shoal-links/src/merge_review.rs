use anyhow::{Context, Result};
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_forge::{RepoRequests, capability::CapabilityRequests};
use shoal_forge_types::{
    PullRequest,
    capability::Capability,
    items::{
        action::Action,
        link::ItemKind,
        reference::{ItemInput, ItemRef},
    },
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{model::Workspace, protocol::RepoTarget};
use shoal_refs::{BranchName, CommitId};

use crate::{Links, daemon::Daemon, place::Access, target::ForgeTarget};

impl Links {
    pub async fn gate_pull_merge(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<ItemInput>,
        action: &mut Action,
        caller: &Caller,
    ) -> Result<()> {
        if !action.merges() {
            return Ok(());
        }
        let head = action.merge_head().cloned();
        let binding = Some(binding(action));
        let reviewed = self.require_pull_review(daemon, target, input, head, binding, caller);
        if let Some(head) = reviewed.await? {
            action.bind_merge_head(head);
        }
        Ok(())
    }

    pub async fn require_pull_review(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        input: Option<ItemInput>,
        head: Option<CommitId>,
        binding: Option<Capability>,
        caller: &Caller,
    ) -> Result<Option<CommitId>> {
        let pull = self.target_item(daemon, target, input, ItemKind::Pr, Access::Read, caller);
        let (target, url) = pull.await?;
        let repository = target_repository(daemon, &self.forges, &target).await?;
        let settings = daemon.settings().settings_in(repository.as_ref()).await?;
        if !daemon.reviews().merge_review_required(&settings, caller) {
            return Ok(None);
        }
        let forge = target.forge()?;
        if let Some(binding) = binding {
            forge.require(binding).context(UNBOUND)?;
        }
        let account = self.target_account(&target, Access::Read, caller);
        let pull = forge.pull_request(&account, &url).await?;
        let local_branch = (!pull.fork).then_some(&pull.head);
        let owner = match pull_owner(daemon, repository.as_ref(), &pull.url, local_branch).await? {
            Some(owner) => Some(owner),
            None => daemon.reviews().pull_reviewer(&url).await?,
        };
        let owner = owner.with_context(|| unreviewable(&pull, repository.is_some()))?;
        let head = match head {
            Some(head) => head,
            None => (pull.head_commit.clone()).context("the forge names no PR head")?,
        };
        (daemon.reviews().require_merge_review(&owner, &head)).await?;
        Ok(Some(head))
    }
}

pub(crate) async fn target_repository(
    daemon: &dyn Daemon,
    forges: &ForgeAccess,
    target: &ForgeTarget,
) -> Result<Option<RepositoryId>> {
    if let Some(place) = target.own_place() {
        return Ok(Some(place.repository_id().clone()));
    }
    let forge = target.forge()?;
    for repository in daemon.repositories().repositories().await? {
        if forges.origin_forge(&repository.path).await.ok().as_ref() == Some(forge) {
            return Ok(Some(repository.id));
        }
    }
    Ok(None)
}

pub(crate) async fn pull_owner(
    daemon: &dyn Daemon,
    repository: Option<&RepositoryId>,
    pull: &ItemRef,
    local_branch: Option<&BranchName>,
) -> Result<Option<Workspace>> {
    let Some(repository) = repository else {
        return Ok(None);
    };
    let Some(branch) = local_branch else {
        return daemon
            .spaces()
            .pull_workspace(repository, pull, pull.pull()?)
            .await;
    };
    match daemon.spaces().branch_owner(repository, branch).await? {
        Some(owner) => daemon.spaces().workspace_by_id(&owner).await.map(Some),
        None => Ok(None),
    }
}

const UNBOUND: &str = "[review] require_for_merge merges only the reviewed head, which this forge cannot hold the merge to";

fn unreviewable(pull: &PullRequest, registered: bool) -> String {
    let url = &pull.url;
    let missing = match (registered, pull.fork) {
        (false, _) => {
            return format!(
                "merging {url} needs a review of its head, and its repository is not registered here; merge it on the forge"
            );
        }
        (true, true) => "no workspace is at a commit of it".to_owned(),
        (true, false) => format!("no workspace owns {}", pull.head),
    };
    format!(
        "merging {url} needs a review of its head, and {missing}; shoal review request {url} reviews the PR"
    )
}

fn binding(action: &Action) -> Capability {
    match action {
        Action::AutoMerge { .. } => Capability::AutoMergeAtHead,
        _ => Capability::MergeAtHead,
    }
}
