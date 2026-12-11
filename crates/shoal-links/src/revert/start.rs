use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_daemon_base::file_copies::keep_copies;
use shoal_daemon_base::log;
use shoal_forge::items::{
    attach,
    revert::{RevertRequests, revert_options},
};
use shoal_forge_types::ForgeRepo;
use shoal_forge_types::capability::Capability;
use shoal_forge_types::items::{create::PullOptions, link::ItemKind, reference::ItemInput};
use shoal_forge_types::items::{reference::ItemRef, revert::MergedPull};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::protocol::operations::OperationSpec;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;
use shoal_store::operations::OperationId;

use super::operation;
use super::record::{GitRevert, RevertRecord};
use crate::{Links, daemon::Daemon, forges};

impl Links {
    /// Start reverting the merged PR `input` names, or the space's linked
    /// PR, from the space `selector` names, as `caller`: through the forge
    /// where it reverts PRs, and else with Git in a new workspace below the
    /// space. Its worker runs in `env`. Returns the ID of the worker's
    /// operation, which callers follow.
    pub async fn start_revert(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        (input, options): (Option<ItemInput>, PullOptions),
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        ensure!(
            options.base.is_none(),
            "a revert targets the reverted PR's base branch"
        );
        let space = self.link_space(daemon, selector).await?;
        daemon.spaces().verify_space(&space).await?;
        let forge = forges::of_space(&self.forges, &space).await?;
        let pr = (self.named_or_linked(input, Some(&space.id), &forge, ItemKind::Pr)).await?;
        let repository = space.repository_id().clone();
        let revert =
            (self.git_revert_unless_forge(daemon, (&forge, &repository), &pr, options)).await?;
        let (git, options) = revert;
        let kept = self.keep_revert_files(&space.id, options).await?;
        let files = kept.1.clone();
        let record = begun(pr, (&space.id, &caller.space_id), kept, git);
        let started = (self.record_revert(&repository, record, (env, caller))).await;
        if started.is_err()
            && let Some(files) = files
        {
            super::step::remove_files(files).await;
        }
        started
    }

    /// Record the revert of `record` in `repository` and start its worker,
    /// as `caller` in `env`, forgetting the revert when the worker does
    /// not start.
    async fn record_revert(
        self: &Arc<Self>,
        repository: &RepositoryId,
        record: RevertRecord,
        (env, caller): (Option<BTreeMap<String, String>>, &Caller),
    ) -> Result<String> {
        let (from, repository) = (record.from.clone(), repository.clone());
        let id = (self.store)
            .write(move |tx| operation::begin(tx, &repository, record))
            .await?;
        let started = self.run_revert_worker(id, &from, env, caller).await;
        if started.is_err() {
            self.forget_revert(id).await;
        }
        started
    }

    /// Start a worker for the revert `id` that acts as `caller` in `env`,
    /// working from the space `from`, and record it as the revert's, under
    /// a claim that lasts until the worker ends.
    pub(super) async fn run_revert_worker(
        self: &Arc<Self>,
        id: OperationId,
        from: &SpaceId,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        // Claim the revert before its worker starts, so that no step the
        // worker takes runs without a claim this daemon run holds.
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [format!("revert:{id}")]);
        let claimed = (self.claims)
            .try_take_recorded(wanted, move |tx, claim| {
                operation::claim(tx, id, claim.into()).map(Some)
            })
            .await?;
        let Some((claim, ())) = claimed else {
            bail!("another worker carries out the revert {id}");
        };
        let spec = OperationSpec::Revert { revert: id.into() };
        let worker = (self.operations.spawn(from.clone(), spec, env, caller)).await?;
        let assigned = worker.clone();
        let assigning = (self.store).write(move |tx| operation::assign(tx, id, &assigned));
        if let Err(error) = assigning.await {
            log!("revert {id} not given its worker {worker} before its first report: {error:#}");
        }
        let operations = self.operations.clone();
        let ended = worker.clone();
        tokio::spawn(async move {
            operations.ended(&ended).await;
            drop(claim);
        });
        Ok(worker)
    }

    /// What a revert of `pr` with Git in `repository` takes, with the
    /// options its PR opens with, where `forge` does not revert PRs itself.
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

    /// Copy the files `options` attach into a directory the revert keeps
    /// until it ends, since the caller's may be gone by the time its PR
    /// opens, and point the body at the copies; that directory, where the
    /// revert attaches files.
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
            *body = attach::retarget(body, &options.attachments, &copies);
        }
        options.attachments = copies;
        Ok((options, Some(root)))
    }
}

/// The record of a new revert of `pr`, opened from the space `from` by a
/// caller of `scope`, with its options and the directory of the copies of
/// their files, and what a revert with Git takes.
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

/// What a revert of `merged`, the PR `pr`, with Git on `branch` takes,
/// with the options its PR opens with.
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
