use std::path::Path;

use anyhow::Result;
use shoal_daemon_base::log;
use shoal_forge::updates::Snapshot;
use shoal_git as git;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};

use super::{cursor::cursor_record, followed::observed_item};
use crate::{Links, daemon::Daemon};

/// What a trial merge of the commits a forge reported a conflict at shows.
#[derive(Debug, PartialEq, Eq)]
enum Trial {
    MissingCommits,
    Conflicts,
    Clean,
    /// Clean against a base that is not the base branch's fetched tip, while
    /// the forge may check mergeability against the tip.
    CleanAtOlderBase,
}

impl Links {
    /// A forge's conflict at commits the space's repository has is settled
    /// by a trial merge of them. Otherwise the next poll confirms it, and a
    /// missing commit at new commits asks for a sync of the repository.
    pub(super) async fn settle_forge_conflicts(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        observations: &mut [(String, Snapshot)],
    ) {
        let unsettled = |snapshot: &Snapshot| snapshot.unsettled_conflict().is_some();
        if !observations.iter().any(|(_, snapshot)| unsettled(snapshot)) {
            return;
        }
        let repository =
            shoal_store::spaces::facts(&self.store.state(), id).and_then(|facts| facts.repository);
        let Some(repository) = repository else {
            return;
        };
        let checkout = match daemon.repositories().repository(&repository).await {
            Ok(checkout) => checkout.path,
            Err(error) => {
                log!("could not find the repository of {id} to check its PR conflicts: {error:#}");
                return;
            }
        };
        let mut fetch = false;
        for (url, snapshot) in observations {
            let seen = self.conflict_seen(id, url, snapshot);
            match settle_conflict(&checkout, snapshot).await {
                Ok(trial) => fetch |= trial == Some(Trial::MissingCommits) && !seen,
                Err(error) => log!("could not check the conflict of {url} in {id}: {error:#}"),
            }
        }
        if fetch {
            daemon.repositories().request_sync(&repository);
        }
    }

    /// Whether the space recorded the item's conflict at the same commits
    /// already, so that a commit no fetch brings, such as a fork's, costs
    /// one sync per head and base.
    fn conflict_seen(&self, id: &SpaceId, url: &str, snapshot: &Snapshot) -> bool {
        let state = self.store.state();
        let commits = snapshot.unsettled_conflict();
        let cursor = cursor_record(&state, id, url).map(|record| record.snapshot);
        let recorded = [observed_item(&state, id, url), cursor];
        (recorded.iter().flatten()).any(|previous| previous.unsettled_conflict() == commits)
    }
}

async fn settle_conflict(repo: &Path, snapshot: &mut Snapshot) -> Result<Option<Trial>> {
    let Some((head, base)) = snapshot.unsettled_conflict() else {
        return Ok(None);
    };
    let trial = trial_merge(repo, head, base, snapshot.base_branch()).await?;
    match trial {
        Trial::Conflicts => snapshot.settle_conflict(true),
        Trial::Clean => snapshot.settle_conflict(false),
        Trial::MissingCommits | Trial::CleanAtOlderBase => {}
    }
    Ok(Some(trial))
}

async fn trial_merge(
    repo: &Path,
    head: &CommitId,
    base: &CommitId,
    base_branch: Option<&BranchName>,
) -> Result<Trial> {
    for commit in [head, base] {
        if !git::has_commit(repo, commit.as_str()).await? {
            return Ok(Trial::MissingCommits);
        }
    }
    let files = git::conflicts::merge_conflicts(repo, head.as_str(), base.as_str()).await?;
    if !files.is_empty() {
        return Ok(Trial::Conflicts);
    }
    let fetched_tip = match base_branch {
        Some(branch) => is_fetched_tip(repo, branch, base).await?,
        None => false,
    };
    Ok(if fetched_tip {
        Trial::Clean
    } else {
        Trial::CleanAtOlderBase
    })
}

/// GitHub reports the base branch's tip from the PR's last update as its
/// base, though it checks mergeability against the current tip.
async fn is_fetched_tip(repo: &Path, branch: &BranchName, base: &CommitId) -> Result<bool> {
    for remote in git::remote_names(repo).await? {
        let reference = git::remote_ref(&remote, branch.as_str());
        if git::ref_exists(repo, &reference).await?
            && git::resolve_commit(repo, &reference, git::run_isolated).await? == *base
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
