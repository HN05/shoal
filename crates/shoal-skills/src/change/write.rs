//! A Git source's change is written in an edit worktree of its clone, then
//! committed and pushed, while the clone stays as the remote has it.
use std::{collections::BTreeMap, fs, io, path::Path};

use anyhow::{Context, Result, bail};
use shoal_git::source_clone::{self, Pushed};
use shoal_refs::CommitId;

use shoal_core::fsutil::atomic::{self, Permissions, ReplaceOptions};

use crate::skill::{File, SKILL_FILE};

type Files = BTreeMap<String, File>;

/// Only the files Shoal read and showed in the diff go, with the folders
/// they leave empty, so a dotfile or a link that no diff showed
/// stays. Every destination is checked before anything changes, so a
/// refusal leaves the folder as it was. Each file is replaced whole, and the
/// files the change drops go only once every new one is written, so a
/// failure or crash midway loses no file the change keeps, and running the
/// change again finishes it.
pub(crate) fn change_folder(
    folder: &Path,
    held: Option<&Files>,
    files: Option<&Files>,
) -> Result<()> {
    check_destinations(folder, held, files)?;
    let empty = Files::new();
    let (held, files) = (held.unwrap_or(&empty), files.unwrap_or(&empty));
    // `SKILL.md` comes first and goes last: the folder reads as the skill
    // while any of its other files is there, so a change cut off midway is
    // found, and finished, by running it again.
    let (skill_file, others): (Vec<_>, Vec<_>) =
        files.iter().partition(|(path, _)| *path == SKILL_FILE);
    for (path, file) in skill_file.into_iter().chain(others) {
        write_file(folder, path, file, held)?;
    }
    let dropped = (held.keys()).filter(|path| !files.contains_key(*path));
    let (skill_file, others): (Vec<_>, Vec<_>) = dropped.partition(|path| *path == SKILL_FILE);
    for path in others.into_iter().chain(skill_file) {
        remove_file(folder, path)?;
    }
    Ok(())
}

fn check_destinations(folder: &Path, held: Option<&Files>, files: Option<&Files>) -> Result<()> {
    ensure_no_link(folder)?;
    let held = held.cloned().unwrap_or_default();
    if held.is_empty() && is_non_empty_dir(folder)? {
        bail!(
            "{} holds files but no SKILL.md Shoal read; move it aside first",
            folder.display()
        );
    }
    for path in files.into_iter().flat_map(BTreeMap::keys) {
        let target = folder.join(path);
        let parents = (target.ancestors().skip(1)).take_while(|parent| *parent != folder);
        for parent in parents {
            let shown = (parent.strip_prefix(folder).ok())
                .and_then(Path::to_str)
                .is_some_and(|relative| held.contains_key(relative));
            if !shown {
                ensure_no_link(parent)?;
            }
        }
        match fs::symlink_metadata(&target) {
            Ok(metadata) if !metadata.is_file() || !held.contains_key(path) => bail!(
                "{} holds something the diff did not show; move it aside first",
                target.display()
            ),
            _ => {}
        }
    }
    Ok(())
}

fn is_non_empty_dir(path: &Path) -> Result<bool> {
    match fs::read_dir(path) {
        Ok(mut entries) => Ok(entries.next().is_some()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("read {}", path.display())),
    }
}

fn remove_file(folder: &Path, path: &str) -> Result<()> {
    let target = folder.join(path);
    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.is_file() => {
            fs::remove_file(&target).with_context(|| format!("remove {}", target.display()))?
        }
        _ => return Ok(()),
    }
    let emptied = target
        .ancestors()
        .skip(1)
        .take_while(|parent| parent.starts_with(folder));
    for parent in emptied {
        match fs::remove_dir(parent) {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound
                ) =>
            {
                break;
            }
            removed => removed.with_context(|| format!("remove {}", parent.display()))?,
        }
    }
    Ok(())
}

fn write_file(folder: &Path, path: &str, file: &File, held: &Files) -> Result<()> {
    let target = folder.join(path);
    let parents: Vec<&Path> = (target.ancestors().skip(1))
        .take_while(|parent| parent.starts_with(folder))
        .collect();
    for parent in parents.into_iter().rev() {
        let shown = (parent.strip_prefix(folder).ok())
            .and_then(Path::to_str)
            .is_some_and(|relative| held.contains_key(relative));
        if shown && fs::symlink_metadata(parent).is_ok_and(|metadata| metadata.is_file()) {
            fs::remove_file(parent).with_context(|| format!("remove {}", parent.display()))?;
        }
        ensure_no_link(parent)?;
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let mode = if file.executable { 0o755 } else { 0o644 };
    atomic::replace_atomically(
        &target,
        &file.contents,
        ReplaceOptions {
            permissions: Permissions::Mode(mode),
            sync: false,
        },
    )
    .with_context(|| format!("write {}", target.display()))
}

fn ensure_no_link(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_dir() => {
            bail!("{} is no folder; move it aside first", path.display())
        }
        _ => Ok(()),
    }
}

pub(crate) struct Commit<'a> {
    pub(crate) base: &'a CommitId,
    pub(crate) relative: &'a str,
    pub(crate) held: Option<&'a Files>,
    pub(crate) files: Option<&'a Files>,
    pub(crate) message: &'a str,
}

/// The worktree goes either way, so a failure leaves the source as the
/// remote has it.
pub(crate) async fn push(
    clone: &Path,
    worktree: &Path,
    commit: Commit<'_>,
) -> Result<Option<CommitId>> {
    source_clone::add_edit_worktree(clone, worktree, commit.base).await?;
    let pushed = commit_and_push(clone, worktree, commit).await;
    let removed = shoal_git::detached::remove(worktree).await;
    let pushed = pushed?;
    removed?;
    Ok(pushed)
}

async fn commit_and_push(
    clone: &Path,
    worktree: &Path,
    commit: Commit<'_>,
) -> Result<Option<CommitId>> {
    let folder = worktree.join(commit.relative);
    let (held, files) = (commit.held.cloned(), commit.files.cloned());
    let changed = move || change_folder(&folder, held.as_ref(), files.as_ref());
    tokio::task::spawn_blocking(changed).await??;
    if !source_clone::commit_path(worktree, commit.relative, commit.message).await? {
        return Ok(None);
    }
    let branch = source_clone::followed_branch(clone).await?;
    if let Pushed::Done(pushed) = source_clone::push(worktree, &branch).await? {
        return Ok(Some(pushed));
    }
    let onto = source_clone::fetch_followed(worktree, &branch).await?;
    source_clone::rebase_unless_changed(worktree, &onto, commit.base, commit.relative).await?;
    match source_clone::push(worktree, &branch).await? {
        Pushed::Done(pushed) => Ok(Some(pushed)),
        Pushed::Rejected => {
            bail!("{branch} moved on again while Shoal rebased onto it; run the command again")
        }
    }
}

#[cfg(test)]
mod tests;
