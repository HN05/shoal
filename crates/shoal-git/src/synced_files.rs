//! The files a worktree's copies keep in step: trees of what a copy holds,
//! the blobs that cross between copies, and the writes of what arrives.
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use shoal_protocol::file_sync::{Blob, FileMode};
use shoal_refs::CommitId;

use super::{run_isolated, temporary_index::TemporaryIndex};

mod holding;
mod watched;
mod writing;

pub use holding::{HeldRef, held_refs, hold};
pub use watched::syncable;
pub use writing::{OnDisk, Replacing, on_disk, still_there, write};

/// The files of a copy now: Git's tree of them, which leaves out what Git
/// ignores and what [`left_out`](super::left_out) leaves out.
pub struct Scan {
    pub tree: String,
    left_out: shoal_protocol::edits::LeftOut,
}

impl Scan {
    /// A file the scan leaves out kept whatever content it had.
    pub fn holds_unchanged(&self, path: &str) -> bool {
        self.left_out.holds(path)
    }
}

pub async fn scan(worktree: &Path) -> Result<Scan> {
    let snapshot = super::changes::snapshot(worktree).await?;
    Ok(Scan {
        tree: snapshot.tree,
        left_out: snapshot.left_out,
    })
}

/// A file whose content differs between two trees, absent where deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Differs {
    pub path: String,
    pub old: Option<Blob>,
    pub new: Option<Blob>,
}

/// Leaves out submodules, which no copy syncs.
pub async fn differing(worktree: &Path, from: &str, to: &str) -> Result<Vec<Differs>> {
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "--raw",
        "--no-renames",
        from,
        to,
        "--",
    ];
    let raw = run_isolated(worktree, &args).await?;
    // Each file is `:old-mode new-mode old new status`, then its path.
    let fields: Vec<&str> = raw.trim_end_matches('\0').split('\0').collect();
    let mut differing = Vec::new();
    for [header, path] in fields.as_chunks::<2>().0 {
        let parts: Vec<&str> = header.trim_start_matches(':').split(' ').collect();
        let [old_mode, new_mode, old, new, _status] = parts[..] else {
            bail!("unexpected raw diff entry {header}");
        };
        let (Some(old), Some(new)) = (entry(old_mode, old), entry(new_mode, new)) else {
            continue;
        };
        differing.push(Differs {
            path: (*path).to_owned(),
            old,
            new,
        });
    }
    Ok(differing)
}

/// The paths of the files `tree` holds that copies sync.
pub async fn paths(worktree: &Path, tree: &str) -> Result<Vec<String>> {
    let listed = run_isolated(
        worktree,
        &[
            "ls-tree",
            "-r",
            "-z",
            "--format=%(objectmode) %(path)",
            tree,
        ],
    )
    .await?;
    Ok((listed.split_terminator('\0'))
        .filter_map(|line| {
            let (mode, path) = line.split_once(' ')?;
            entry(mode, "")?.map(|_| path.to_owned())
        })
        .collect())
}

/// None for an entry no copy syncs; Some(None) for an absent one.
fn entry(mode: &str, id: &str) -> Option<Option<Blob>> {
    let mode = match mode {
        "000000" => return Some(None),
        "100644" => FileMode::Regular,
        "100755" => FileMode::Executable,
        "120000" => FileMode::Symlink,
        _ => return None,
    };
    let id = id.to_owned();
    Some(Some(Blob { id, mode }))
}

fn mode_bits(mode: FileMode) -> &'static str {
    match mode {
        FileMode::Regular => "100644",
        FileMode::Executable => "100755",
        FileMode::Symlink => "120000",
    }
}

/// The blobs `tree` holds at `paths`; a path it lacks is absent.
pub async fn blobs_at(
    worktree: &Path,
    tree: &str,
    paths: &[&str],
) -> Result<BTreeMap<String, Blob>> {
    let mut blobs = BTreeMap::new();
    for batch in batches(paths) {
        let mut args = vec![
            "--literal-pathspecs",
            "ls-tree",
            "-r",
            "-z",
            "--full-tree",
            tree,
            "--",
        ];
        args.extend(batch);
        let listed = run_isolated(worktree, &args).await?;
        // Each entry is `mode type id`, a tab, then its path.
        for line in listed.split('\0').filter(|line| !line.is_empty()) {
            let (header, path) = line.split_once('\t').context("unexpected ls-tree entry")?;
            let parts: Vec<&str> = header.split(' ').collect();
            let [mode, _kind, id] = parts[..] else {
                bail!("unexpected ls-tree entry {line}");
            };
            if let Some(Some(blob)) = entry(mode, id) {
                blobs.insert(path.to_owned(), blob);
            }
        }
    }
    Ok(blobs)
}

/// `paths` in groups whose arguments stay well within the system's limit.
fn batches<'a>(paths: &[&'a str]) -> Vec<Vec<&'a str>> {
    const BATCH_BYTES: usize = 64 * 1024;
    let mut batches: Vec<Vec<&str>> = Vec::new();
    let mut bytes = BATCH_BYTES;
    for path in paths {
        if bytes + path.len() >= BATCH_BYTES {
            batches.push(Vec::new());
            bytes = 0;
        }
        bytes += path.len() + 1;
        batches.last_mut().expect("a batch").push(path);
    }
    batches
}

pub async fn read(worktree: &Path, ids: &[&str]) -> Result<HashMap<String, Vec<u8>>> {
    super::changes::read_blobs(worktree, ids).await
}

/// Stores each of `contents` as it is, as the copy that sent it stored
/// it, in one Git process. Answers their blobs in order.
pub async fn store(worktree: &Path, contents: &[&[u8]]) -> Result<Vec<String>> {
    if contents.is_empty() {
        return Ok(Vec::new());
    }
    let staged = tempfile::tempdir().context("make a directory for the blobs to store")?;
    let mut files = Vec::new();
    for (index, bytes) in contents.iter().enumerate() {
        let file = staged.path().join(index.to_string());
        tokio::fs::write(&file, bytes)
            .await
            .with_context(|| format!("write {}", file.display()))?;
        files.push(
            file.to_str()
                .context("a temporary path in UTF-8")?
                .to_owned(),
        );
    }
    let mut command = super::isolated_command(worktree);
    command.args(["hash-object", "-w", "--no-filters", "--stdin-paths"]);
    let listed = writing::stdin_paths(files.iter().map(String::as_str));
    let stored = super::bounded(command).input(listed).output().await?;
    let ids: Vec<String> = stored.lines().map(str::to_owned).collect();
    ensure!(
        ids.len() == contents.len(),
        "git stored {} of {} blobs",
        ids.len(),
        contents.len()
    );
    Ok(ids)
}

/// `tree` with each file of `files` at its blob, or without it. An entry
/// in the way of one, as a file where a directory goes, goes with it.
pub async fn with_files(
    worktree: &Path,
    tree: &str,
    files: &[(&str, Option<&Blob>)],
) -> Result<String> {
    let index = TemporaryIndex::empty(worktree)?;
    index.run(&["read-tree", tree]).await?;
    let absent = "0".repeat(tree.len());
    // Removals first, so a file can take the place of a directory.
    let (removed, added): (Vec<_>, Vec<_>) = files.iter().partition(|(_, blob)| blob.is_none());
    let mut info = Vec::new();
    for (path, blob) in removed.into_iter().chain(added) {
        let entry = match blob {
            Some(blob) => format!("{} {}\t{path}\0", mode_bits(blob.mode), blob.id),
            None => format!("0 {absent}\t{path}\0"),
        };
        info.extend_from_slice(entry.as_bytes());
    }
    index
        .run_with_input(&["update-index", "--replace", "-z", "--index-info"], info)
        .await?;
    Ok(index.run(&["write-tree"]).await?.trim().to_owned())
}

/// A tree kept aside under a ref of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub reference: String,
    pub commit: CommitId,
}

/// Keeps `tree` as a commit with no parent, under the first number
/// `under` (a ref prefix ending in `/`) has no ref at.
pub async fn keep(worktree: &Path, under: &str, tree: &str, message: &str) -> Result<Kept> {
    let index = TemporaryIndex::empty(worktree)?;
    let commit = index.run(&["commit-tree", tree, "-m", message]).await?;
    let commit = commit.trim();
    let listed = super::refs::list(worktree, &[under]).await?;
    let numbers = listed
        .iter()
        .filter_map(|kept| kept.name.strip_prefix(under)?.parse().ok());
    let number = numbers.max().map_or(1, |last: u64| last + 1);
    let reference = format!("{under}{number}");
    // The empty old value refuses a ref that is there already.
    run_isolated(worktree, &["update-ref", &reference, commit, ""]).await?;
    Ok(Kept {
        reference,
        commit: CommitId::from(commit),
    })
}

/// The tree of `commit`.
pub async fn tree_of(worktree: &Path, commit: &CommitId) -> Result<String> {
    let tree = format!("{commit}^{{tree}}");
    let parsed = run_isolated(worktree, &["rev-parse", "--verify", &tree]).await?;
    Ok(parsed.trim().to_owned())
}

#[cfg(test)]
mod tests;
