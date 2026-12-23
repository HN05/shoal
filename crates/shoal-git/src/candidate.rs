//! Merge queue candidates: the commits a batch of PRs becomes on top of a
//! base commit. A candidate writes only objects, in the repository's common
//! directory. See "Merge queue candidates" in `docs/design/git.md`.
use std::path::Path;

use anyhow::{Context, Result};
use shoal_refs::CommitId;

use crate::{merge_methods, merge_tree::trial};

pub(crate) mod objects;
mod recorded;

use objects::Objects;
use recorded::RecordedCommit;

/// The PRs of a batch, in queue order, by the method that merges them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Batch {
    /// Each PR's head: its commits beyond the base are replayed one by one.
    Rebase(Vec<CommitId>),
    Squash(Vec<SquashedPr>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SquashedPr {
    pub head: CommitId,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub tip: CommitId,
    /// One outcome for each PR of the batch, in its order.
    pub prs: Vec<PrOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrOutcome {
    /// The candidate holds the PR's changes up to `last`. Where the PR
    /// added nothing that the candidate before it lacked, `last` is the
    /// candidate before it.
    Replayed { head: CommitId, last: CommitId },
    /// The PR conflicts with the candidate before it, which leaves it out.
    Conflicted { head: CommitId, paths: Vec<String> },
    /// The method cannot replay the PR, which the candidate leaves out.
    Unreplayable { head: CommitId, cause: Unreplayable },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unreplayable {
    /// A rebase meets this commit, which has no parent, as one that
    /// `git subtree add` brings in.
    Parentless(CommitId),
    /// A squash finds no history that the PR shares with the candidate.
    Unrelated,
}

enum Replay {
    Applied(CommitId),
    Conflicted(Vec<String>),
    Unreplayable(Unreplayable),
}

impl Replay {
    fn outcome(self, head: &CommitId) -> PrOutcome {
        let head = head.clone();
        match self {
            Replay::Applied(last) => PrOutcome::Replayed { head, last },
            Replay::Conflicted(paths) => PrOutcome::Conflicted { head, paths },
            Replay::Unreplayable(cause) => PrOutcome::Unreplayable { head, cause },
        }
    }
}

/// Builds the candidate of `batch` on `base`. Every head must be in `repo`.
pub async fn build(repo: &Path, base: &CommitId, batch: &Batch) -> Result<Candidate> {
    let objects = Objects::open(repo).await?;
    let built = built(&objects, base, batch).await;
    objects.close().await?;
    built
}

async fn built(objects: &Objects, base: &CommitId, batch: &Batch) -> Result<Candidate> {
    let mut tip = base.clone();
    let mut prs = Vec::new();
    for (head, method) in methods(batch) {
        let replayed = replay(objects, base, &tip, head, method).await;
        let replayed = replayed.with_context(|| format!("replay the PR at {head}"))?;
        if let Replay::Applied(last) = &replayed {
            tip = last.clone();
        }
        prs.push(replayed.outcome(head));
    }
    Ok(Candidate { tip, prs })
}

enum Method<'a> {
    Rebase,
    Squash(&'a str),
}

fn methods(batch: &Batch) -> Vec<(&CommitId, Method<'_>)> {
    match batch {
        Batch::Rebase(heads) => heads.iter().map(|head| (head, Method::Rebase)).collect(),
        Batch::Squash(prs) => (prs.iter())
            .map(|pr| (&pr.head, Method::Squash(&pr.message)))
            .collect(),
    }
}

async fn replay(
    objects: &Objects,
    base: &CommitId,
    tip: &CommitId,
    head: &CommitId,
    method: Method<'_>,
) -> Result<Replay> {
    match method {
        Method::Rebase => rebase(objects, base, tip, head).await,
        Method::Squash(message) => squash(objects, tip, head, message).await,
    }
}

/// Copies each commit of `base..head` onto `tip`, as `git rebase` picks
/// them: merges flattened, and commits whose changes `base` has since
/// taken left out. A commit that changes nothing once copied is dropped.
async fn rebase(
    objects: &Objects,
    base: &CommitId,
    tip: &CommitId,
    head: &CommitId,
) -> Result<Replay> {
    let (mut last, mut last_tree) = (tip.clone(), objects.tree_of(tip).await?);
    for commit in series(objects, base, head).await? {
        let recorded = RecordedCommit::read(objects, &commit).await?;
        let Some(parent) = &recorded.parent else {
            return Ok(Replay::Unreplayable(Unreplayable::Parentless(commit)));
        };
        let merge_base = format!("--merge-base={parent}");
        let revisions = [merge_base.as_str(), last.as_str(), commit.as_str()];
        let tree = match trial::merge(objects.git(), last.as_str(), &revisions).await? {
            trial::Merged::Tree(tree) => tree,
            trial::Merged::Conflicts(paths) => return Ok(Replay::Conflicted(paths)),
        };
        if tree == last_tree && !started_empty(objects, &recorded, parent).await? {
            continue;
        }
        last = recorded.copy(objects, &tree, &last).await?;
        last_tree = tree;
    }
    Ok(Replay::Applied(last))
}

async fn series(objects: &Objects, base: &CommitId, head: &CommitId) -> Result<Vec<CommitId>> {
    let range = format!("{base}...{head}");
    let args = [
        "rev-list",
        "--reverse",
        "--topo-order",
        "--no-merges",
        "--right-only",
        "--cherry-pick",
        &range,
        "--",
    ];
    let listed = objects.output(&args).await?;
    Ok(listed.lines().map(CommitId::from).collect())
}

/// `git rebase` keeps a commit that changed nothing in the first place.
async fn started_empty(
    objects: &Objects,
    recorded: &RecordedCommit,
    parent: &CommitId,
) -> Result<bool> {
    Ok(recorded.tree == objects.tree_of(parent).await?)
}

/// One commit on `tip` with the changes of `head` since it forked, by the
/// author and committer of `head`, with `message`.
async fn squash(
    objects: &Objects,
    tip: &CommitId,
    head: &CommitId,
    message: &str,
) -> Result<Replay> {
    if !objects.related(tip, head).await? {
        return Ok(Replay::Unreplayable(Unreplayable::Unrelated));
    }
    let revisions = [tip.as_str(), head.as_str()];
    let tree = match trial::merge(objects.git(), tip.as_str(), &revisions).await? {
        trial::Merged::Tree(tree) => tree,
        trial::Merged::Conflicts(paths) => return Ok(Replay::Conflicted(paths)),
    };
    if tree == objects.tree_of(tip).await? {
        return Ok(Replay::Applied(tip.clone()));
    }
    let message = merge_methods::cleaned_message(objects.git(), message).await?;
    let recorded = RecordedCommit::read(objects, head).await?;
    let squashed = recorded.with_message(message.into_bytes());
    Ok(Replay::Applied(squashed.copy(objects, &tree, tip).await?))
}

#[cfg(test)]
mod tests;
