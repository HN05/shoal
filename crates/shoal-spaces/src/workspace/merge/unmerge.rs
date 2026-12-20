//! Preparing an unmerge: finding a workspace's latest local merge and
//! checking that undoing it changes only what it should.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context, Result, bail};
use shoal_refs::{BranchName, CommitId};

use super::{clean_checkout, local_commit, records::RecordedMerge};
use crate::{
    forge::items::action::MergeMethod,
    git::{
        self,
        default_branch::DefaultBranchLookup,
        unmerge::{
            first_parent_chain, holds_commits_of, merge_has_own_changes, merged_parents,
            merges_between, pushed, tip_commit,
        },
    },
    model::{Repository, UnmergePlan, Workspace},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::{State, Store};

impl Spaces {
    /// The unmerge runs in the workspace, so one cleanup removed has to be
    /// restored first.
    pub async fn unmerge_workspace(&self, selector: &SpaceSelector) -> Result<Workspace> {
        let error = match self.workspace(selector).await {
            Ok(workspace) => return Ok(workspace),
            Err(error) => error,
        };
        let Some(id) = selector.given_id().cloned() else {
            return Err(error);
        };
        match removed_name(&self.store.state(), &id) {
            Some(name) => bail!(
                "workspace {name} was removed; restore it with shoal restore {id}, then unmerge it"
            ),
            None => Err(error),
        }
    }

    /// The caller holds the repository's Git gate while it plans.
    pub async fn prepare_unmerge(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<UnmergePlan> {
        let workspace = self.workspace(selector).await?;
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        let default =
            git::default_branch::resolve(&repo.path, DefaultBranchLookup::Discover).await?;
        let branch = workspace.require_branch("unmerging")?.clone();
        let held = self.held_merges(&repo, &default).await?;
        let (merge, later) = latest_merge_of(&held, &branch)
            .with_context(|| format!("{default} holds no local merge of {branch} to undo"))?;
        ensure_unpushed(&repo, &default, merge).await?;
        self.ensure_no_merge_pushes(&repo, &default).await?;
        self.ensure_unmanaged_checkout(&repo, &default, "unmerge")
            .await?;
        let checkout = clean_checkout(&repo, &default).await?;
        let tip = local_commit(&repo, &default).await?;
        if tip != merge.merge.result {
            ensure_replayable(&self.store, &repo, &tip, merge, later).await?;
        }
        Ok(UnmergePlan {
            workspace,
            repo,
            default_branch: default,
            checkout,
            merge: merge.id,
            branch,
            source: merge.merge.source.clone(),
            previous: merge.merge.previous.clone(),
            result: merge.merge.result.clone(),
            tip,
        })
    }
}

fn removed_name(state: &State, id: &SpaceId) -> Option<String> {
    let removed = crate::restore::records::stored(state, id)?;
    Some(removed.name.to_string())
}

/// Also returns the merges after it.
fn latest_merge_of<'a>(
    held: &'a [RecordedMerge],
    branch: &BranchName,
) -> Option<(&'a RecordedMerge, &'a [RecordedMerge])> {
    let index = held
        .iter()
        .rposition(|recorded| recorded.merge.branch == *branch)?;
    Some((&held[index], &held[index + 1..]))
}

impl Spaces {
    /// Refuses while a merge of the repository has yet to push, which would
    /// publish the default branch the unmerge rewrites.
    async fn ensure_no_merge_pushes(&self, repo: &Repository, default: &BranchName) -> Result<()> {
        let pushing = crate::merges::operation::pending_pushes_in(&self.store.state(), &repo.id)?;
        if let Some(id) = pushing.first() {
            let workspace = match self.workspace_by_id(id).await {
                Ok(workspace) => shoal_selectors::Selector::from(workspace.number).to_string(),
                Err(_) => id.to_string(),
            };
            bail!(
                "the merge of workspace {workspace} has yet to push {default}, which would publish what shoal unmerge undoes; run shoal unmerge again once that merge ends"
            );
        }
        Ok(())
    }
}

/// Refuses a merge whose result the upstream holds, as the last fetch saw
/// it: others may have its commits.
async fn ensure_unpushed(
    repo: &Repository,
    default: &BranchName,
    merge: &RecordedMerge,
) -> Result<()> {
    let (branch, result) = (&merge.merge.branch, merge.merge.result.as_str());
    if !pushed(&repo.path, default, result).await? {
        return Ok(());
    }
    let revert = revert_command(repo, merge).await?;
    // A merge commit or fast-forward leaves the branch's commits in the
    // default branch, which a revert keeps; a squash or rebase copied them.
    let again = match merge.merge.method {
        MergeMethod::Merge => format!(
            "Git then counts {branch}'s commits as merged, so merging it again brings in only newer commits"
        ),
        MergeMethod::Squash | MergeMethod::Rebase => {
            format!("merging {branch} again then brings its changes back")
        }
    };
    bail!(
        "{default} was pushed with the merge of {branch}, so shoal unmerge cannot undo it; undo it with {revert} and push that. {again}"
    )
}

/// Reverts a squash commit, or a merge commit made on the default branch,
/// as one. A rebase or fast-forward reverts each commit it brought, unless
/// merges among them, which `git revert` takes only one at a time, need the
/// inverse diff.
async fn revert_command(repo: &Repository, merge: &RecordedMerge) -> Result<String> {
    let path = &repo.path;
    let (previous, result) = (merge.merge.previous.as_str(), merge.merge.result.as_str());
    if merge.merge.method == MergeMethod::Squash {
        return Ok(format!("git revert {result}"));
    }
    let merge_commit = !merged_parents(path, result).await?.is_empty()
        && tip_commit(path, &format!("{result}^1")).await? == previous;
    Ok(if merge_commit {
        format!("git revert -m 1 {result}")
    } else if merges_between(path, previous, result).await? {
        format!("git diff {result} {previous} | git apply --index, then a commit,")
    } else {
        format!("git revert {previous}..{result}")
    })
}

/// Refuses history that does not follow first parents, or a merge in it
/// that brings in the commits the unmerge takes out: the replay would put
/// them back. A recorded merge is named by its workspace, so the user can
/// unmerge it first.
async fn ensure_replayable(
    store: &Store,
    repo: &Repository,
    tip: &CommitId,
    merge: &RecordedMerge,
    later: &[RecordedMerge],
) -> Result<()> {
    let path = &repo.path;
    let (source, previous, branch) = (
        merge.merge.source.as_str(),
        merge.merge.previous.as_str(),
        &merge.merge.branch,
    );
    let chain = first_parent_chain(path, tip.as_str(), merge.merge.result.as_str())
        .await?
        .with_context(|| format!("the history after {branch} merged does not follow its first parents, so it cannot be replayed"))?;
    for recorded in later {
        if holds_commits_of(path, recorded.merge.source.as_str(), source, previous).await? {
            let workspace = recorded.merge.workspace_id.clone();
            let shown = shoal_store::spaces::shown(&store.state(), &workspace);
            bail!(
                "the later merge of {} contains {branch}'s commits, so replaying it would bring them back; unmerge it first with shoal unmerge -s {}",
                recorded.merge.branch,
                shown
            );
        }
    }
    for commit in &chain {
        let parents = merged_parents(path, commit.as_str()).await?;
        if !parents.is_empty() && merge_has_own_changes(path, commit.as_str()).await? {
            bail!(
                "the later merge commit {commit} has changes of its own, such as a conflict resolution, which replaying it would drop; undo it first"
            );
        }
        for parent in parents {
            if holds_commits_of(path, parent.as_str(), source, previous).await? {
                bail!(
                    "the later merge commit {commit} brings in {branch}'s commits, so replaying it would bring them back; undo it first"
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
