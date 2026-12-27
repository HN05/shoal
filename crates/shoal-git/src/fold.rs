//! Folding a worktree's work into another worktree of its repository: its
//! branch merges in and its unsaved files carry over as unsaved changes. A
//! fold works everything out first, so one that would not apply cleanly, or
//! would touch a file the receiver has unsaved changes to, changes nothing.
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use shoal_refs::CommitId;

use crate::forge::items::action::MergeMethod;

use super::{
    checkpoint,
    merge_into::{self, Source, Target},
    merge_methods::Applied,
    merge_tree::{self, Merge},
    run_isolated,
};

pub struct Fold<'a> {
    pub repo: &'a Path,
    pub source: Source<'a>,
    pub carry_from: &'a Path,
    pub into: Target<'a>,
}

#[derive(Debug)]
pub struct Folded {
    pub merged: merge_into::Merged,
    pub commits: Vec<String>,
    pub carried: Vec<String>,
}

struct Unsaved {
    head: CommitId,
    snapshot: CommitId,
    paths: Vec<String>,
    ignores_case: bool,
}

struct Planned {
    merge: (Applied, CommitId),
    carried: Option<(String, Vec<String>)>,
}

pub async fn fold(fold: Fold<'_>) -> Result<Folded> {
    let planned = plan(&fold).await?;
    let (applied, onto) = planned.merge;
    let mut folded = Folded {
        commits: commits(fold.repo, fold.into.commit, fold.source.commit).await?,
        merged: apply(fold.repo, &fold.source, &fold.into, applied, onto).await?,
        carried: Vec::new(),
    };
    if let (Some(worktree), Some((tree, paths))) = (fold.into.worktree, planned.carried) {
        write_files(worktree, &tree, &paths).await?;
        folded.carried = paths;
    }
    Ok(folded)
}

async fn plan(fold: &Fold<'_>) -> Result<Planned> {
    let worktree = (fold.into.worktree).context("the work folds into a worktree")?;
    let own = unsaved(worktree).await?;
    let merge = merge_onto(fold.repo, &fold.source, &fold.into, &own).await?;
    let carried = carried_tree(fold.repo, fold.carry_from, (worktree, &own), &merge.1).await?;
    Ok(Planned { merge, carried })
}

async fn apply(
    repo: &Path,
    source: &Source<'_>,
    into: &Target<'_>,
    applied: Applied,
    onto: CommitId,
) -> Result<merge_into::Merged> {
    let updated = merge_into::advance(repo, source, into, applied).await?;
    Ok(merge_into::Merged {
        fast_forward: onto == *source.commit && source.method == MergeMethod::Merge,
        commit: onto,
        updated,
    })
}

async fn merge_onto(
    repo: &Path,
    source: &Source<'_>,
    into: &Target<'_>,
    own: &Unsaved,
) -> Result<(Applied, CommitId)> {
    let contained = super::is_ancestor(
        repo,
        source.commit.as_str(),
        into.commit.as_str(),
        super::isolated_command,
    );
    if contained.await? {
        return Ok((Applied::Unchanged, into.commit.clone()));
    }
    let applied = merge_into::merged_commit(repo, source, into).await?;
    let onto = match &applied {
        Applied::Commit(commit) => commit.clone(),
        Applied::Unchanged => into.commit.clone(),
        Applied::Conflicts(report) => {
            let reason = format!("{} does not apply cleanly", source.branch);
            bail!(
                "{reason} onto {}, so nothing changed\n{report}",
                into.branch
            );
        }
    };
    let changed = changed_paths(repo, into.commit.as_str(), onto.as_str()).await?;
    let touched = overlap(&changed, own);
    if !touched.is_empty() {
        bail!(
            "merging {} changes files {} has uncommitted changes to, so nothing changed: {}",
            source.branch,
            into.branch,
            touched.join(", ")
        );
    }
    Ok((applied, onto))
}

async fn carried_tree(
    repo: &Path,
    from: &Path,
    (receiver, own): (&Path, &Unsaved),
    onto: &CommitId,
) -> Result<Option<(String, Vec<String>)>> {
    let theirs = unsaved(from).await?;
    if theirs.paths.is_empty() {
        return Ok(None);
    }
    let base = format!("--merge-base={}", theirs.head);
    let args = [base.as_str(), onto.as_str(), theirs.snapshot.as_str()];
    let tree = match merge_tree::write_tree(repo, &args).await? {
        Merge::Clean(stdout) => stdout.lines().next().unwrap_or_default().to_owned(),
        Merge::Conflicted(_) => {
            bail!("the uncommitted files do not apply onto the merged work, so nothing changed")
        }
    };
    // Only those the merged work and the receiver's own files lack, so a
    // fold that already carried them carries them no more.
    let carried = changed_paths(repo, onto.as_str(), &tree).await?;
    let lacking = changed_paths(repo, own.snapshot.as_str(), &tree).await?;
    let paths: Vec<String> = (carried.into_iter())
        .filter(|path| lacking.contains(path))
        .collect();
    if paths.is_empty() {
        return Ok(None);
    }
    ensure_carriable(&paths, receiver, own).await?;
    Ok(Some((tree, paths)))
}

async fn ensure_carriable(paths: &[String], receiver: &Path, own: &Unsaved) -> Result<()> {
    let touched = overlap(paths, own);
    if !touched.is_empty() {
        bail!(
            "the uncommitted files would change files with uncommitted changes there, so nothing changed: {}",
            touched.join(", ")
        );
    }
    let ignored = checkpoint::ignored_among(receiver, paths.iter().cloned()).await?;
    if !ignored.is_empty() {
        bail!(
            "the uncommitted files would replace ignored files there, so nothing changed: {}",
            ignored.join(", ")
        );
    }
    Ok(())
}

async fn unsaved(worktree: &Path) -> Result<Unsaved> {
    let snapshot = checkpoint::snapshot(worktree, "Unsaved files", checkpoint::Files::All).await?;
    let paths = changed_paths(worktree, snapshot.head.as_str(), snapshot.commit.as_str()).await?;
    Ok(Unsaved {
        head: snapshot.head,
        snapshot: snapshot.commit,
        paths,
        ignores_case: super::config::ignores_case(worktree).await?,
    })
}

async fn changed_paths(repo: &Path, from: &str, to: &str) -> Result<Vec<String>> {
    let names = run_isolated(
        repo,
        &["diff", "--no-renames", "--name-only", "-z", from, to, "--"],
    )
    .await?;
    Ok(names
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

fn overlap(paths: &[String], own: &Unsaved) -> Vec<String> {
    let collides = |path: &str| {
        (own.paths.iter()).any(|other| checkpoint::collides(path, other, own.ignores_case))
    };
    (paths.iter())
        .filter(|path| collides(path))
        .cloned()
        .collect()
}

async fn commits(repo: &Path, previous: &CommitId, source: &CommitId) -> Result<Vec<String>> {
    let range = format!("{previous}..{source}");
    let log = run_isolated(
        repo,
        &[
            "log",
            "--reverse",
            "--no-decorate",
            "--format=%h %s",
            &range,
            "--",
        ],
    )
    .await?;
    Ok(log.lines().map(str::to_owned).collect())
}

async fn write_files(worktree: &Path, tree: &str, paths: &[String]) -> Result<()> {
    let mut command = super::isolated_command_without_submodules(worktree);
    command
        .env("GIT_LITERAL_PATHSPECS", "1")
        .args(["restore", &format!("--source={tree}"), "--worktree"])
        .args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
    super::bounded(command)
        .input(paths.join("\0"))
        .output()
        .await
        .context("write the carried files")
        .map(drop)
}

#[cfg(test)]
mod tests;
