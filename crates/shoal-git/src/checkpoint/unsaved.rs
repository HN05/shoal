//! The size of the files a checkpoint would add to HEAD, read from one
//! `git status` where it tells which files `git diff HEAD` lists, without
//! the untracked files every snapshot leaves out.
use std::path::Path;

use anyhow::Result;
use shoal_protocol::edits::MAX_SNAPSHOT_FILE_BYTES;

use crate::{fsutil::off_runtime, left_out};

use super::run_isolated;

/// `None` when an untracked directory
/// is a nested repository or a submodule changed, since a snapshot records
/// only the commit of either, not its files, or when an untracked file is
/// too large for any snapshot to hold.
pub async fn unsaved_bytes(worktree: &Path) -> Result<Option<u64>> {
    let Some(unsaved) = read_status(worktree).await? else {
        return Ok(None);
    };
    if !unsaved.large_files.is_empty() {
        return Ok(None);
    }
    Ok(Some(unsaved.bytes(worktree).await?))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Unsaved {
    changed: Vec<String>,
    undecided: Vec<String>,
    untracked: Vec<String>,
    /// The untracked files too large for a snapshot, which none holds.
    pub(super) large_files: Vec<String>,
}

pub(super) async fn read_status(worktree: &Path) -> Result<Option<Unsaved>> {
    let status = run_isolated(
        worktree,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--ignore-submodules=none",
            "--no-renames",
        ],
    )
    .await?;
    let Some(mut unsaved) = parse_status(&status) else {
        return Ok(None);
    };
    let untracked = std::mem::take(&mut unsaved.untracked);
    let untracked = left_out::split(worktree, untracked, MAX_SNAPSHOT_FILE_BYTES).await?;
    unsaved.untracked = untracked.kept;
    unsaved.large_files = untracked.left_out.large_files;
    Ok(Some(unsaved))
}

fn parse_status(status: &str) -> Option<Unsaved> {
    let mut unsaved = Unsaved::default();
    let mut entries = status.split('\0').filter(|entry| !entry.is_empty());
    while let Some(entry) = entries.next() {
        let (kind, rest) = entry.split_once(' ')?;
        match kind {
            // Git lists a nested repository as its directory, without
            // descending.
            "?" if rest.ends_with('/') => return None,
            "?" => unsaved.untracked.push(rest.to_owned()),
            "1" | "2" => {
                let changed = Changed::parse(rest, if kind == "1" { 8 } else { 9 })?;
                if changed.submodule.starts_with('S') {
                    return None;
                }
                // A rename's original path follows as its own entry.
                if kind == "2" {
                    unsaved.undecided.extend(entries.next().map(str::to_owned));
                }
                unsaved.add(changed.path, kind == "1" && diff_lists(changed.code));
            }
            "u" => unsaved.add(rest.splitn(10, ' ').last()?, false),
            _ => {}
        }
    }
    Some(unsaved)
}

impl Unsaved {
    pub(super) fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.undecided.is_empty() && self.untracked.is_empty()
    }

    pub(super) async fn bytes(self, worktree: &Path) -> Result<u64> {
        let changed = match any_exists(worktree, &self.undecided).await? {
            true => changed_by_diff(worktree).await?,
            false => self.changed,
        };
        let files = changed.into_iter().chain(self.untracked).collect();
        total_size(worktree, files).await
    }

    fn add(&mut self, path: &str, listed: bool) {
        match listed {
            true => self.changed.push(path.to_owned()),
            false => self.undecided.push(path.to_owned()),
        }
    }
}

struct Changed<'a> {
    code: &'a str,
    submodule: &'a str,
    path: &'a str,
}

impl<'a> Changed<'a> {
    fn parse(rest: &'a str, fields: usize) -> Option<Self> {
        let mut fields = rest.splitn(fields, ' ');
        Some(Self {
            code: fields.next()?,
            submodule: fields.next()?,
            path: fields.last()?,
        })
    }
}

fn diff_lists(code: &str) -> bool {
    let mut code = code.chars();
    let (Some(index), Some(worktree)) = (code.next(), code.next()) else {
        return false;
    };
    match (index, worktree) {
        // An intent-to-add entry.
        ('.', 'A') => false,
        // HEAD has the index's copy, which the worktree's differs from.
        ('.', _) => true,
        // A diff may take a deletion and an addition as one rename.
        ('D', _) => false,
        // HEAD has no copy, or the worktree has none, which adds nothing.
        ('A', _) | (_, 'D') => true,
        // The worktree has the index's copy, which differs from HEAD's.
        (_, '.') => true,
        // The worktree differs from the index, perhaps back to HEAD's copy.
        _ => false,
    }
}

async fn any_exists(worktree: &Path, paths: &[String]) -> Result<bool> {
    if paths.is_empty() {
        return Ok(false);
    }
    let (worktree, paths) = (worktree.to_owned(), paths.to_vec());
    off_runtime::run(move || {
        Ok((paths.iter()).any(|path| std::fs::symlink_metadata(worktree.join(path)).is_ok()))
    })
    .await
}

async fn changed_by_diff(worktree: &Path) -> Result<Vec<String>> {
    let changed = run_isolated(worktree, &["diff", "-z", "--name-only", "HEAD", "--"]).await?;
    Ok((changed.split('\0'))
        .filter(|file| !file.is_empty())
        .map(str::to_owned)
        .collect())
}

async fn total_size(worktree: &Path, files: Vec<String>) -> Result<u64> {
    let worktree = worktree.to_owned();
    off_runtime::run(move || {
        let mut bytes = 0;
        for file in files {
            // A deleted tracked file is listed as changed and adds nothing.
            if let Ok(metadata) = std::fs::symlink_metadata(worktree.join(file)) {
                bytes += metadata.len();
            }
        }
        Ok(bytes)
    })
    .await
}

#[cfg(test)]
mod tests;
