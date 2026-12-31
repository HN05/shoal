//! Replacing a copy's files with what sync took: each path only while it
//! still holds a content sync may replace, read right before it goes.
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path};

use anyhow::{Context as _, Result, ensure};
use shoal_protocol::file_sync::{Blob, FileMode};

/// What a path holds as a scan would take it, or `Blocked` where sync must
/// not act: below a symlink or a file, or a directory with files in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnDisk {
    Holds(Option<Blob>),
    Blocked,
}

/// One file to write: its new content, absent to delete it, and the
/// contents its path may hold for the write to replace them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacing {
    pub path: String,
    pub new: Option<Blob>,
    pub replaces: Vec<Option<Blob>>,
}

impl Replacing {
    fn takes(&self, on_disk: &OnDisk) -> Step {
        match on_disk {
            OnDisk::Holds(held) if *held == self.new => Step::Done,
            OnDisk::Holds(held) if self.replaces.contains(held) => Step::Write,
            OnDisk::Holds(_) | OnDisk::Blocked => Step::Leave,
        }
    }
}

enum Step {
    Done,
    Write,
    Leave,
}

/// Writes each of `files` whose path still holds a content it replaces, as
/// `tree` holds the new contents, deletions first. Answers the paths that
/// hold their new content now; the others stay as they were.
pub async fn write(worktree: &Path, tree: &str, files: &[Replacing]) -> Result<BTreeSet<String>> {
    let (deletions, additions): (Vec<&Replacing>, Vec<&Replacing>) =
        files.iter().partition(|file| file.new.is_none());
    let mut done = delete(worktree, &deletions).await?;
    let held = on_disk(worktree, additions.iter().map(|file| file.path.as_str())).await?;
    let mut restored = Vec::new();
    for file in additions {
        match file.takes(&held[&file.path]) {
            Step::Done => {
                done.insert(file.path.clone());
            }
            Step::Write => {
                clear_empty_directory(&worktree.join(&file.path))?;
                restored.push(file.path.as_str());
            }
            Step::Leave => {}
        }
    }
    restore(worktree, tree, &restored).await?;
    done.extend(restored.into_iter().map(str::to_owned));
    Ok(done)
}

async fn delete(worktree: &Path, deletions: &[&Replacing]) -> Result<BTreeSet<String>> {
    let held = on_disk(worktree, deletions.iter().map(|file| file.path.as_str())).await?;
    let mut done = BTreeSet::new();
    for file in deletions {
        match file.takes(&held[&file.path]) {
            Step::Done => {}
            Step::Write => {
                remove(&worktree.join(&file.path))?;
                prune_empty_parents(worktree, &file.path);
            }
            Step::Leave => continue,
        }
        done.insert(file.path.clone());
    }
    Ok(done)
}

/// What each of `paths` holds now.
pub async fn on_disk<'a>(
    worktree: &Path,
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeMap<String, OnDisk>> {
    let paths: Vec<&str> = paths.into_iter().collect();
    let mut held = BTreeMap::new();
    let mut files = Vec::new();
    for path in paths {
        let kind = kind_of(worktree, path)?;
        match kind {
            Kind::Absent => held.insert(path.to_owned(), OnDisk::Holds(None)),
            Kind::Blocked => held.insert(path.to_owned(), OnDisk::Blocked),
            Kind::Symlink(target) => {
                let id = hash_bytes(worktree, target).await?;
                let blob = Blob {
                    id,
                    mode: FileMode::Symlink,
                };
                held.insert(path.to_owned(), OnDisk::Holds(Some(blob)))
            }
            Kind::File(mode) => {
                files.push((path, mode));
                None
            }
        };
    }
    let ids = hash_files(worktree, files.iter().map(|(path, _)| *path)).await?;
    ensure!(
        ids.len() == files.len(),
        "git hashed {} of {} files",
        ids.len(),
        files.len()
    );
    for ((path, mode), id) in files.into_iter().zip(ids) {
        held.insert(path.to_owned(), OnDisk::Holds(Some(Blob { id, mode })));
    }
    Ok(held)
}

/// Whether a scan leaves a file at `path` out while it is still there, as
/// for an ignored one, rather than gone.
pub fn still_there(worktree: &Path, path: &str) -> Result<bool> {
    Ok(matches!(
        kind_of(worktree, path)?,
        Kind::File(_) | Kind::Symlink(_)
    ))
}

enum Kind {
    Absent,
    Blocked,
    File(FileMode),
    Symlink(Vec<u8>),
}

fn kind_of(worktree: &Path, path: &str) -> Result<Kind> {
    let relative = Path::new(path);
    let mut at = worktree.to_path_buf();
    let components: Vec<Component<'_>> = relative.components().collect();
    let Some((last, parents)) = components.split_last() else {
        return Ok(Kind::Blocked);
    };
    for parent in parents {
        let Component::Normal(name) = parent else {
            return Ok(Kind::Blocked);
        };
        at.push(name);
        match std::fs::symlink_metadata(&at) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Ok(Kind::Blocked),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Kind::Absent),
            Err(error) => return Err(error).with_context(|| format!("inspect {}", at.display())),
        }
    }
    let Component::Normal(name) = last else {
        return Ok(Kind::Blocked);
    };
    at.push(name);
    let metadata = match std::fs::symlink_metadata(&at) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Kind::Absent),
        Err(error) => return Err(error).with_context(|| format!("inspect {}", at.display())),
    };
    if metadata.is_symlink() {
        let target = std::fs::read_link(&at).with_context(|| format!("read {}", at.display()))?;
        return Ok(Kind::Symlink(target.into_os_string().into_encoded_bytes()));
    }
    if metadata.is_dir() {
        let empty = (std::fs::read_dir(&at)?).next().is_none();
        return Ok(if empty { Kind::Absent } else { Kind::Blocked });
    }
    if !metadata.is_file() {
        return Ok(Kind::Blocked);
    }
    let executable = metadata.permissions().mode() & 0o111 != 0;
    Ok(Kind::File(if executable {
        FileMode::Executable
    } else {
        FileMode::Regular
    }))
}

/// The blob each file's content is, through the filters a scan applies.
async fn hash_files<'a>(
    worktree: &Path,
    paths: impl Iterator<Item = &'a str>,
) -> Result<Vec<String>> {
    let listed = stdin_paths(paths);
    if listed.is_empty() {
        return Ok(Vec::new());
    }
    let mut command = super::super::isolated_command(worktree);
    command.args(["hash-object", "--stdin-paths"]);
    let hashed = super::super::bounded(command)
        .input(listed)
        .output()
        .await?;
    Ok(hashed.lines().map(str::to_owned).collect())
}

/// `paths` as `--stdin-paths` reads them, one C-quoted path a line, so a
/// carriage return, a newline or a leading quote reaches Git as it is.
pub(super) fn stdin_paths<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<u8> {
    let mut listed = Vec::new();
    for path in paths {
        listed.push(b'"');
        for byte in path.bytes() {
            match byte {
                b'"' | b'\\' => listed.extend([b'\\', byte]),
                b'\n' => listed.extend(b"\\n"),
                b'\r' => listed.extend(b"\\r"),
                b'\t' => listed.extend(b"\\t"),
                0..0x20 | 0x7f => listed.extend(format!("\\{byte:03o}").bytes()),
                _ => listed.push(byte),
            }
        }
        listed.extend(b"\"\n");
    }
    listed
}

async fn hash_bytes(worktree: &Path, bytes: Vec<u8>) -> Result<String> {
    let mut command = super::super::isolated_command(worktree);
    command.args(["hash-object", "--stdin", "--no-filters"]);
    let hashed = super::super::bounded(command).input(bytes).output().await?;
    Ok(hashed.trim().to_owned())
}

/// Removes the file at `path`; one already gone, or below a file now, is
/// gone.
fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(())
        }
        Err(error) => Err(error).with_context(|| format!("delete {}", path.display())),
    }
}

/// Removes the directories a deletion emptied, up to the worktree.
fn prune_empty_parents(worktree: &Path, path: &str) {
    let mut parent = Path::new(path).parent();
    while let Some(directory) = parent.filter(|directory| !directory.as_os_str().is_empty()) {
        if std::fs::remove_dir(worktree.join(directory)).is_err() {
            return;
        }
        parent = directory.parent();
    }
}

/// An empty directory where a file goes, which [`on_disk`] takes as absent.
fn clear_empty_directory(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => {
            std::fs::remove_dir(path).with_context(|| format!("remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

async fn restore(worktree: &Path, tree: &str, paths: &[&str]) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let listed: Vec<u8> = (paths.iter())
        .flat_map(|path| [path.as_bytes(), b"\0"])
        .flatten()
        .copied()
        .collect();
    let source = format!("--source={tree}");
    let mut command = super::super::isolated_command_without_submodules(worktree);
    command.args([
        "--literal-pathspecs",
        "restore",
        &source,
        "--worktree",
        "--pathspec-from-file=-",
        "--pathspec-file-nul",
    ]);
    super::super::bounded(command)
        .input(listed)
        .output()
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
