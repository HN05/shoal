use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::Context;

use super::{
    off_runtime,
    subvolume::{Btrfs, Subvolumes},
};

/// Entries the source lacks are removed at every depth, so deletions in the
/// source stay deleted.
pub fn copy_worktree(source: &Path, destination: &Path) -> io::Result<()> {
    mirror_children(source, destination, |name| name != ".git")
}

pub(crate) fn mirror_children(
    source: &Path,
    destination: &Path,
    include: fn(&OsStr) -> bool,
) -> io::Result<()> {
    remove_entries_missing_from(source, destination, include)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if include(&entry.file_name()) {
            copy_entry(&entry.path(), &destination.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn remove_entries_missing_from(
    source: &Path,
    destination: &Path,
    include: fn(&OsStr) -> bool,
) -> io::Result<()> {
    for entry in fs::read_dir(destination)? {
        let entry = entry?;
        if include(&entry.file_name()) && source.join(entry.file_name()).symlink_metadata().is_err()
        {
            remove_existing(&entry.path())?;
        }
    }
    Ok(())
}

fn copy_entry(source: &Path, destination: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(source)?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        remove_existing(destination)?;
        std::os::unix::fs::symlink(fs::read_link(source)?, destination)?;
    } else if file_type.is_dir() {
        if destination.is_symlink() || (destination.exists() && !destination.is_dir()) {
            remove_existing(destination)?;
        }
        fs::create_dir_all(destination)?;
        mirror_children(source, destination, |_| true)?;
        fs::set_permissions(destination, metadata.permissions())?;
    } else {
        // Copying onto an existing path would write through a symlink or a
        // hard link to a file outside the destination.
        remove_existing(destination)?;
        fs::copy(source, destination)?;
        fs::set_permissions(destination, metadata.permissions())?;
    }
    Ok(())
}

fn remove_existing(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
            fs::remove_dir_all(path)
        }
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Fails instead of falling back to a full copy, which would cost the disk
/// space cloning saves.
pub async fn clone_tree(source: &Path, destination: &Path) -> anyhow::Result<()> {
    let (from, to) = (source.to_owned(), destination.to_owned());
    if off_runtime::run(move || Ok(snapshot_root(&Btrfs, &from, &to))).await? {
        return Ok(());
    }
    reflink_tree(source, destination).await
}

/// A source holding subvolumes, whose files a snapshot leaves out, is left
/// to a reflink.
fn snapshot_root(volumes: &impl Subvolumes, source: &Path, destination: &Path) -> bool {
    volumes.is_root(source)
        && !volumes.holds_subvolumes(source)
        && volumes.snapshot(source, destination).is_ok()
}

async fn reflink_tree(source: &Path, destination: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let (from, to) = (source.to_owned(), destination.to_owned());
        tokio::task::spawn_blocking(move || clone_file(&from, &to))
            .await?
            .with_context(|| format!("clone {}", destination.display()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut command = tokio::process::Command::new("cp");
        crate::env::hand_down(command.as_std_mut());
        command
            .args([
                "--reflink=always",
                "--archive",
                "--no-target-directory",
                "--",
            ])
            .arg(source)
            .arg(destination);
        let result = crate::subprocess::output(command).await;
        if result.is_err() {
            let _ = remove_existing(destination);
        }
        result
            .map(drop)
            .with_context(|| format!("clone {}", destination.display()))
    }
}

pub(crate) fn clone_or_copy(source: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    if clone_file(source, destination).is_ok() {
        return Ok(());
    }
    let copied = copy_entry(source, destination);
    if copied.is_err() {
        let _ = remove_existing(destination);
    }
    copied
}

/// A clonefile(2) that fails partway, as on a full disk, leaves nothing
/// behind.
#[cfg(target_os = "macos")]
fn clone_file(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    // clone(2) flag: clone a symlink itself instead of its target.
    const CLONE_NOFOLLOW: u32 = 0x0001;
    let from = std::ffi::CString::new(source.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(destination.as_os_str().as_bytes())?;
    // SAFETY: both arguments are NUL-terminated paths that outlive the call.
    let status = unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), CLONE_NOFOLLOW) };
    if status == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    // An existing destination was there before the call.
    if error.kind() != io::ErrorKind::AlreadyExists {
        let _ = remove_existing(destination);
    }
    Err(error)
}

pub async fn clear_worktree(path: &Path) -> anyhow::Result<()> {
    let path = path.to_owned();
    off_runtime::run(move || {
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            if entry.file_name() != ".git" {
                let child = entry.path();
                remove_existing(&child).with_context(|| format!("remove {}", child.display()))?;
            }
        }
        Ok(())
    })
    .await
}

pub async fn clone_worktree(source: &Path, destination: &Path) -> anyhow::Result<()> {
    let from = source.to_owned();
    let names = off_runtime::run(move || {
        let mut names = Vec::new();
        for entry in fs::read_dir(&from)? {
            names.push(entry?.file_name());
        }
        Ok(names)
    })
    .await?;
    for name in names.into_iter().filter(|name| name != ".git") {
        let (from, to) = (source.join(&name), destination.join(&name));
        if clone_tree(&from, &to).await.is_ok() {
            continue;
        }
        off_runtime::run(move || {
            remove_existing(&to)?;
            copy_entry(&from, &to).with_context(|| format!("copy {}", to.display()))
        })
        .await?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    Renamed,
    /// Copied to another filesystem; the source is still there.
    Copied,
}

pub async fn move_directory(source: &Path, destination: &Path) -> anyhow::Result<Moved> {
    match fs::rename(source, destination) {
        Ok(()) => return Ok(Moved::Renamed),
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {}
        Err(error) => {
            return Err(error).with_context(|| {
                format!("move {} to {}", source.display(), destination.display())
            });
        }
    }
    copy_directory(source, destination).await?;
    Ok(Moved::Copied)
}

/// The destination directory's own attributes, and with them its identity,
/// stay unchanged.
pub async fn copy_directory(source: &Path, destination: &Path) -> anyhow::Result<()> {
    let entries = fs::read_dir(source)
        .and_then(|entries| {
            entries
                .map(|entry| Ok(entry?.path()))
                .collect::<io::Result<Vec<_>>>()
        })
        .with_context(|| format!("read {}", source.display()))?;
    if entries.is_empty() {
        return Ok(());
    }
    copy_keeping_attributes(&entries, destination)
        .await
        .with_context(|| format!("copy {} to {}", source.display(), destination.display()))
}

pub async fn clone_or_copy_keeping_times(source: &Path, destination: &Path) -> anyhow::Result<()> {
    if clone_tree(source, destination).await.is_ok() {
        return Ok(());
    }
    copy_keeping_attributes(&[source], destination)
        .await
        .with_context(|| format!("copy {}", source.display()))
}

pub async fn copy_missing(source: &Path, destination: &Path) -> anyhow::Result<u64> {
    let (from, to) = (source.to_owned(), destination.to_owned());
    let missing = off_runtime::run(move || {
        missing_entries(&from, &to).with_context(|| format!("compare with {}", from.display()))
    })
    .await?;
    let mut copied = 0;
    for (from, to) in missing {
        clone_or_copy_keeping_times(&from, &to).await?;
        copied += off_runtime::run(move || {
            count_files(&to).with_context(|| format!("read {}", to.display()))
        })
        .await?;
    }
    Ok(copied)
}

/// Only a directory on both sides is compared further down, so no symbolic
/// link is followed.
fn missing_entries(source: &Path, destination: &Path) -> io::Result<Vec<(PathBuf, PathBuf)>> {
    let mut missing = Vec::new();
    let mut pending = vec![(source.to_owned(), destination.to_owned())];
    while let Some((from, to)) = pending.pop() {
        match fs::symlink_metadata(&to) {
            Ok(existing) => {
                if existing.is_dir() && fs::symlink_metadata(&from)?.is_dir() {
                    for entry in fs::read_dir(&from)? {
                        let entry = entry?;
                        pending.push((entry.path(), to.join(entry.file_name())));
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => missing.push((from, to)),
            Err(error) => return Err(error),
        }
    }
    Ok(missing)
}

fn count_files(path: &Path) -> io::Result<u64> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() {
        return Ok(u64::from(metadata.is_file() || metadata.is_symlink()));
    }
    let mut count = 0;
    for entry in fs::read_dir(path)? {
        count += count_files(&entry?.path())?;
    }
    Ok(count)
}

async fn copy_keeping_attributes(
    sources: &[impl AsRef<OsStr>],
    destination: &Path,
) -> anyhow::Result<()> {
    let mut command = tokio::process::Command::new("cp");
    crate::env::hand_down(command.as_std_mut());
    command.args(["-pPR", "--"]).args(sources).arg(destination);
    crate::subprocess::output(command).await.map(drop)
}

#[cfg(test)]
mod tests;
