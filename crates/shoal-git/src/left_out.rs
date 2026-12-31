//! The untracked files no snapshot keeps: build output in a directory that a
//! cache tag marks, as Cargo marks every target directory, and files over a
//! size limit. Every snapshot leaves out the same files, so its trees compare.
use std::{io::Read as _, path::Path};

use anyhow::Result;
use shoal_protocol::edits::{LeftOut, MAX_SNAPSHOT_FILE_BYTES};
use tokio::process::Command;

use crate::fsutil::off_runtime;

const CACHE_TAG: &str = "CACHEDIR.TAG";

/// The header that <https://bford.info/cachedir/> requires a cache tag to
/// start with.
const CACHE_TAG_SIGNATURE: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Untracked {
    pub kept: Vec<String>,
    pub left_out: LeftOut,
}

/// Ignore patterns for `git clean -e`, which keeps ignored files and the
/// directories that hold them. A pathspec exclusion would not keep the
/// directory of an excluded file.
pub(crate) fn ignore_patterns(left_out: &LeftOut) -> Vec<String> {
    let dirs = (left_out.cache_dirs.iter()).map(|dir| format!("/{}/", escaped(dir)));
    let files = (left_out.large_files.iter()).map(|file| format!("/{}", escaped(file)));
    dirs.chain(files).collect()
}

/// `path` as a gitignore pattern that matches only itself. The leading `/`
/// that anchors it also keeps a leading `!` or `#` literal.
fn escaped(path: &str) -> String {
    let mut pattern = String::with_capacity(path.len());
    for character in path.chars() {
        if matches!(character, '\\' | '*' | '?' | '[') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    if pattern.ends_with(' ') {
        pattern.insert(pattern.len() - 1, '\\');
    }
    pattern
}

/// Stage every change of the worktree at `root` into the index that `git`'s
/// commands use, except the untracked files [`split`] leaves out.
pub(crate) async fn stage(root: &Path, git: impl Fn(&[&str]) -> Command) -> Result<LeftOut> {
    // Without a pathspec, `--update` covers the whole tree; `:/` would fail
    // on an index that tracks no file.
    crate::output(git(&["add", "--update"])).await?;
    let untracked = untracked(root, &git).await?;
    if !untracked.kept.is_empty() {
        let paths: Vec<u8> = (untracked.kept.iter())
            .flat_map(|path| [path.as_bytes(), b"\0"])
            .flatten()
            .copied()
            .collect();
        let add = git(&[
            "--literal-pathspecs",
            "add",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ]);
        crate::bounded(add).input(paths).output().await?;
    }
    Ok(untracked.left_out)
}

/// The untracked files that `git` lists for the worktree at `root`, split
/// into those a snapshot keeps and those it leaves out.
pub(crate) async fn untracked(root: &Path, git: impl Fn(&[&str]) -> Command) -> Result<Untracked> {
    let listed = git(&[
        "ls-files",
        "-z",
        "--others",
        "--exclude-standard",
        "--",
        ":/",
    ]);
    let listed = crate::output(listed).await?;
    let paths = listed.split_terminator('\0').map(str::to_owned).collect();
    split(root, paths, MAX_SNAPSHOT_FILE_BYTES).await
}

/// Leave out of `paths`, untracked ones relative to `root`, those under a
/// tagged cache directory and files over `max_file_bytes`. A tag at `root`
/// itself counts for nothing, since a worktree is no cache.
pub(crate) async fn split(
    root: &Path,
    paths: Vec<String>,
    max_file_bytes: u64,
) -> Result<Untracked> {
    let root = root.to_owned();
    off_runtime::run(move || {
        let tagged = (paths.iter())
            .filter_map(|path| path.strip_suffix(CACHE_TAG)?.strip_suffix('/'))
            .filter(|dir| holds_cache_tag(&root.join(dir)));
        let cache_dirs = outermost(tagged.map(str::to_owned).collect());
        let mut rest = paths;
        rest.retain(|path| !cache_dirs.iter().any(|dir| inside(dir, path)));
        let (large_files, kept) = (rest.into_iter()).partition(|path| {
            file_bytes(&root.join(path)).is_some_and(|bytes| bytes > max_file_bytes)
        });
        Ok(Untracked {
            kept,
            left_out: LeftOut {
                cache_dirs,
                large_files,
            },
        })
    })
    .await
}

/// Whether `path`, relative to `root`, is or lies in a directory below
/// `root` that a cache tag marks. `tagged` remembers each directory's
/// answer across calls.
pub(crate) fn in_cache_dir(
    root: &Path,
    path: &str,
    tagged: &mut std::collections::HashMap<String, bool>,
) -> bool {
    let mut dir = path;
    while !dir.is_empty() {
        let holds =
            (tagged.entry(dir.to_owned())).or_insert_with(|| holds_cache_tag(&root.join(dir)));
        if *holds {
            return true;
        }
        dir = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
    false
}

fn holds_cache_tag(dir: &Path) -> bool {
    let mut header = [0; CACHE_TAG_SIGNATURE.len()];
    std::fs::File::open(dir.join(CACHE_TAG))
        .and_then(|mut tag| tag.read_exact(&mut header))
        .is_ok_and(|()| header == CACHE_TAG_SIGNATURE)
}

fn outermost(mut dirs: Vec<String>) -> Vec<String> {
    dirs.sort();
    let mut kept: Vec<String> = Vec::new();
    for dir in dirs {
        if !kept.iter().any(|outer| inside(outer, &dir)) {
            kept.push(dir);
        }
    }
    kept
}

fn inside(dir: &str, path: &str) -> bool {
    path.strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// `None` for a directory, such as a nested repository Git lists whole, or
/// for a file deleted meanwhile.
fn file_bytes(path: &Path) -> Option<u64> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    (!metadata.is_dir()).then_some(metadata.len())
}

#[cfg(test)]
pub(crate) fn tag_as_cache(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(CACHE_TAG), CACHE_TAG_SIGNATURE).unwrap();
}

#[cfg(test)]
mod tests;
