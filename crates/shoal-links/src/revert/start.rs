use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use anyhow::{Context, Result, ensure};
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_daemon_base::file_copies::keep_copies;
use shoal_forge::items::revert::{RevertRequests, revert_options};
use shoal_forge_types::ForgeRepo;
use shoal_forge_types::capability::Capability;
use shoal_forge_types::items::{
    attach::references, create::PullOptions, link::ItemKind, reference::ItemInput,
};
use shoal_forge_types::items::{reference::ItemRef, revert::MergedPull};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;
use shoal_store::operations::OperationId;

use super::operation;
use super::record::{GitRevert, RevertRecord};
use crate::{Links, daemon::Daemon, forges};

impl Links {
    pub async fn start_revert(
        self: &Arc<Self>,
        daemon: Arc<dyn Daemon>,
        selector: &SpaceSelector,
        (input, options): (Option<ItemInput>, PullOptions),
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        ensure!(
            options.base.is_none(),
            "a revert targets the reverted PR's base branch"
        );
        let space = self.link_space(&*daemon, selector).await?;
        daemon.spaces().verify_space(&space).await?;
        let forge = forges::of_space(&self.forges, &space).await?;
        let pr = (self.named_or_linked(input, Some(&space.id), &forge, ItemKind::Pr)).await?;
        let repository = space.repository_id().clone();
        let revert =
            (self.git_revert_unless_forge(&*daemon, (&forge, &repository), &pr, options)).await?;
        let (git, options) = revert;
        let kept = self.keep_revert_files(&space.id, options).await?;
        let files = kept.1.clone();
        let record = begun(pr, (&space.id, &caller.space_id), kept, git);
        let started = (self.record_revert(daemon, &repository, record, (env, caller))).await;
        if started.is_err()
            && let Some(files) = files
        {
            super::finish::remove_files(files).await;
        }
        started
    }

    pub(super) async fn record_revert(
        self: &Arc<Self>,
        daemon: Arc<dyn Daemon>,
        repository: &RepositoryId,
        record: RevertRecord,
        (env, caller): (Option<BTreeMap<String, String>>, &Caller),
    ) -> Result<String> {
        let (from, repository) = (record.from.clone(), repository.clone());
        let subject = format!("revert:{}", uuid::Uuid::new_v4());
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [subject]);
        let claimed = (self.claims)
            .try_take_recorded(wanted, move |tx, claim| {
                operation::begin_claimed(tx, &repository, record, claim.into()).map(Some)
            })
            .await?;
        let (claim, id) = claimed.context("the new revert was not claimed")?;
        let started = self
            .start_revert_worker(daemon, id, claim, &from, (env, caller))
            .await;
        if started.is_err() {
            self.forget_revert(id).await;
        }
        started
    }

    pub(super) async fn start_revert_worker(
        self: &Arc<Self>,
        daemon: Arc<dyn Daemon>,
        id: OperationId,
        claim: Claim,
        from: &SpaceId,
        (env, caller): (Option<BTreeMap<String, String>>, &Caller),
    ) -> Result<String> {
        let carrier = claim.id();
        let recorded = self
            .operations
            .record_revert(from.clone(), id, claim, caller)
            .await?;
        let owner = super::owner::RevertOwner::register(self, daemon, id, carrier);
        recorded.start_supervised(env, owner).await
    }

    /// The workspace's branch is chosen now, while no other takes it, so a
    /// creation that runs again after a crash finds the workspace by it.
    async fn git_revert_unless_forge(
        &self,
        daemon: &dyn Daemon,
        (forge, repository): (&ForgeRepo, &RepositoryId),
        pr: &ItemRef,
        options: PullOptions,
    ) -> Result<(Option<GitRevert>, PullOptions)> {
        if forge.supports(Capability::RevertPrs) {
            return Ok((None, options));
        }
        let account = self.forges.agent_account();
        let merged = forge.merged_pull(&account, pr.pull()?).await?;
        let name = format!("revert-{}", merged.item.number);
        let reserved = operation::reserved_branches(&self.store.state(), repository)?;
        let spaces = daemon.spaces();
        let branch = spaces
            .available_branch(repository, &name, &reserved)
            .await?;
        let (git, options) = git_revert(&merged, (pr, branch), options)?;
        Ok((Some(git), options))
    }

    /// The caller's files may be gone by the time the revert's PR opens.
    async fn keep_revert_files(
        &self,
        owner: &SpaceId,
        mut options: PullOptions,
    ) -> Result<(PullOptions, Option<PathBuf>)> {
        if options.attachments.is_empty() {
            return Ok((options, None));
        }
        let root = (self.operations.paths().revert_files()).join(uuid::Uuid::new_v4().to_string());
        let (owner, text, originals) = (
            owner.clone(),
            options.body.clone().unwrap_or_default(),
            options.attachments.clone(),
        );
        let kept = root.clone();
        let copies = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&kept).with_context(|| format!("create {}", kept.display()))?;
            keep_copies(&kept, &owner, &text, &originals).map(|copies| copies.attachments)
        })
        .await??;
        if let Some(body) = &mut options.body {
            *body = references::retarget(body, &options.attachments, &copies);
        }
        options.attachments = copies;
        Ok((options, Some(root)))
    }
}

fn begun(
    pr: ItemRef,
    (from, scope): (&SpaceId, &SpaceId),
    (options, files): (PullOptions, Option<PathBuf>),
    git: Option<GitRevert>,
) -> RevertRecord {
    RevertRecord {
        pr,
        from: from.clone(),
        scope: scope.clone(),
        options,
        files,
        git,
        workspace: None,
        start: None,
        worker: None,
        opened: None,
        failure: None,
        cancelled: false,
        resumed: false,
    }
}

fn git_revert(
    merged: &MergedPull,
    (pr, branch): (&ItemRef, BranchName),
    options: PullOptions,
) -> Result<(GitRevert, PullOptions)> {
    let summary = (merged.item.pr.as_ref()).context("only PRs revert")?;
    let options = revert_options(&merged.item, options);
    let title = options.title.as_deref().unwrap_or_default();
    let git = GitRevert {
        id: SpaceId::generate(),
        name: branch.to_string(),
        base: summary.base.clone(),
        message: format!("{title}\n\nThis reverts {pr}."),
        merged: merged.facts(),
    };
    Ok((git, options))
}

#[cfg(test)]
mod tests;
