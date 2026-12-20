//! The records of local merges into the default branch, which `shoal
//! unmerge` undoes. They follow what the default branch holds when a merge
//! execution or an unmerge ends, not what the worker reports, and the ones
//! that can no longer be undone go.
use crate::Spaces;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use std::collections::HashMap;

use anyhow::Result;
use shoal_refs::{BranchName, CommitId};

use super::tracking_ref;
use crate::{
    forge::items::action::MergeMethod,
    git::{
        self,
        unmerge::{first_parent_chain, holds_commits_of, merge_result, replay_identity},
    },
    log,
    model::{MergePlan, Repository, UnmergePlan},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalMerge {
    pub repository_id: RepositoryId,
    pub default_branch: BranchName,
    pub workspace_id: SpaceId,
    /// The workspace's name when it merged.
    pub workspace: String,
    pub branch: BranchName,
    /// The branch's commit that merged.
    pub source: CommitId,
    /// The default branch's commit before the merge.
    pub previous: CommitId,
    /// The default branch's commit the merge left it at.
    pub result: CommitId,
    pub method: MergeMethod,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedMerge {
    pub id: i64,
    pub merge: LocalMerge,
}

pub use shoal_daemon_base::merges::RecordChange;

impl Spaces {
    /// The caller holds the repository's Git gate. A failure only logs, so
    /// the execution's outcome stands.
    pub async fn update_merge_records(&self, change: &RecordChange) {
        let RecordChange::Merge(plan) = change;
        if let Err(error) = self.record_merge(plan).await {
            log!("merge records not updated: {error:#}");
        }
    }

    /// The caller holds the repository's Git gate. A failure only logs, so
    /// the unmerge's outcome stands.
    pub(crate) async fn update_unmerged_records(&self, plan: &UnmergePlan, now: &CommitId) {
        if let Err(error) = self.record_unmerge(plan, now).await {
            log!("merge records not updated after the unmerge: {error:#}");
        }
    }

    /// Records the merge as the default branch's first-parent history shows
    /// it, so a commit made after it is not taken for part of it. A failed,
    /// rolled back or empty merge records nothing. Records the upstream now
    /// has go, since they can no longer be undone.
    pub async fn record_merge(&self, plan: &MergePlan) -> Result<()> {
        let repo = &plan.repo.path;
        let default = &plan.default_refresh.branch;
        let previous = &plan.default_refresh.commit;
        let Some(tip) = git::status::local_branch_commit(repo, default).await? else {
            return Ok(());
        };
        let merged = merge_result(repo, tip.as_str(), previous, &plan.source, plan.method).await?;
        let Some(result) = merged else {
            return Ok(());
        };
        let merge = LocalMerge {
            repository_id: plan.repo.id.clone(),
            default_branch: default.clone(),
            workspace_id: plan.workspace.id.clone(),
            workspace: plan.workspace.name.to_string(),
            branch: plan.branch.clone(),
            source: plan.source.clone(),
            previous: previous.clone(),
            result,
            method: plan.method,
        };
        (self.store)
            .write(move |db| {
                rows::insert(db, &merge);
                Ok(())
            })
            .await?;
        let pushed = self.pushed_merges(&plan.repo, default).await?;
        self.forget_merges(pushed).await
    }

    /// Oldest first. Records of merges it no longer holds go.
    pub async fn held_merges(
        &self,
        repo: &Repository,
        default: &BranchName,
    ) -> Result<Vec<RecordedMerge>> {
        let tip = git::unmerge::tip_commit(&repo.path, &git::local_ref(default)).await?;
        let mut held = Vec::new();
        let mut gone = Vec::new();
        for recorded in self.recorded_merges(repo, default).await? {
            let result = recorded.merge.result.as_str();
            match git::is_ancestor(&repo.path, result, tip.as_str(), git::isolated_command).await? {
                true => held.push(recorded),
                false => gone.push(recorded.id),
            }
        }
        self.forget_merges(gone).await?;
        Ok(held)
    }

    /// Drops the undone merge's record, and rewrites the commits of later
    /// merges a replay recreated, once the default branch stands at `now`.
    /// A default branch the unmerge left as it was changes nothing.
    async fn record_unmerge(&self, plan: &UnmergePlan, now: &CommitId) -> Result<()> {
        if *now == plan.tip {
            return Ok(());
        }
        if plan.tip == plan.result {
            if *now == plan.previous {
                self.forget_merges(vec![plan.merge]).await?;
            }
            return Ok(());
        }
        let Some(rewritten) = replayed_commits(plan, now).await? else {
            return Ok(());
        };
        let (undone, repository_id, default) = (
            plan.merge,
            plan.repo.id.clone(),
            plan.default_branch.clone(),
        );
        self.store
            .write(move |tx| replace_replayed(tx, undone, &repository_id, &default, &rewritten))
            .await
    }

    /// As the last fetch saw it.
    async fn pushed_merges(&self, repo: &Repository, default: &BranchName) -> Result<Vec<i64>> {
        let Some(tracking) = tracking_ref(&repo.path, default).await? else {
            return Ok(Vec::new());
        };
        let mut pushed = Vec::new();
        for recorded in self.recorded_merges(repo, default).await? {
            let result = recorded.merge.result.as_str();
            if git::is_ancestor(&repo.path, result, &tracking, git::isolated_command).await? {
                pushed.push(recorded.id);
            }
        }
        Ok(pushed)
    }

    async fn recorded_merges(
        &self,
        repo: &Repository,
        default: &BranchName,
    ) -> Result<Vec<RecordedMerge>> {
        Ok(rows::list(&self.store.state(), &repo.id, default))
    }

    async fn forget_merges(&self, ids: Vec<i64>) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        (self.store)
            .write(move |db| {
                rows::delete(db, &ids);
                Ok(())
            })
            .await
    }

    /// Every recorded merge, oldest first.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn recorded_local_merges(&self) -> Result<Vec<RecordedMerge>> {
        Ok(rows::all(&self.store.state()))
    }
}

/// Maps each commit a replay recreated, and the merge's result, to the
/// commit that took its place. `None` unless `now` is that replay: the
/// merged branch's commits gone, and each commit in place of one before with
/// the same author, date and message, so other changes to the default
/// branch rewrite no record.
async fn replayed_commits(
    plan: &UnmergePlan,
    now: &CommitId,
) -> Result<Option<HashMap<CommitId, CommitId>>> {
    let repo = &plan.repo.path;
    let (previous, now) = (plan.previous.as_str(), now.as_str());
    let (Some(replayed), Some(replays)) = (
        first_parent_chain(repo, plan.tip.as_str(), plan.result.as_str()).await?,
        first_parent_chain(repo, now, previous).await?,
    ) else {
        return Ok(None);
    };
    if replayed.len() != replays.len()
        || holds_commits_of(repo, now, plan.source.as_str(), previous).await?
    {
        return Ok(None);
    }
    for (old, new) in replayed.iter().zip(&replays) {
        if replay_identity(repo, old.as_str()).await? != replay_identity(repo, new.as_str()).await?
        {
            return Ok(None);
        }
    }
    let mut rewritten: HashMap<CommitId, CommitId> = replayed.into_iter().zip(replays).collect();
    rewritten.insert(plan.result.clone(), plan.previous.clone());
    Ok(Some(rewritten))
}

/// Does both in one transaction.
fn replace_replayed(
    tx: &Write<'_>,
    undone: i64,
    repository_id: &RepositoryId,
    default: &BranchName,
    rewritten: &HashMap<CommitId, CommitId>,
) -> Result<()> {
    rows::delete(tx, &[undone]);
    for recorded in rows::list(&tx.state(), repository_id, default) {
        rows::rewrite(tx, &recorded, rewritten)?;
    }
    Ok(())
}

pub(crate) mod rows;
