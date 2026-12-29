//! Files the service believes because only root can have written them.
use std::{
    fs::File,
    io::{self, Read as _, Write as _},
    os::fd::{AsFd, OwnedFd},
    path::Path,
};

use anyhow::{Context as _, Result, ensure};
use rustix::{
    fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, Stat, fstat, openat, renameat, unlinkat},
    io::Errno,
};

/// The user who must own what the service believes, and whom nobody else may
/// have let write to it.
#[derive(Debug, Clone, Copy)]
pub struct Owner(u32);

impl Owner {
    pub const ROOT: Self = Self(0);

    #[cfg(test)]
    pub fn this_user() -> Self {
        Self(rustix::process::geteuid().as_raw())
    }

    fn vouches_for(self, stat: &Stat, kind: FileType) -> Result<()> {
        ensure!(
            FileType::from_raw_mode(stat.st_mode) == kind,
            "it is no {kind:?}"
        );
        ensure!(
            stat.st_uid == self.0,
            "user {} owns it, not {}",
            stat.st_uid,
            self.0
        );
        let others = Mode::WGRP | Mode::WOTH;
        ensure!(
            !Mode::from_raw_mode(stat.st_mode).intersects(others),
            "others than its owner may write to it"
        );
        Ok(())
    }
}

/// The text of the file at `path`, whose directory must be trusted too: whoever
/// writes to that could put another file in place.
pub fn read(path: &Path, owner: Owner, limit: u64) -> Result<String> {
    let parent = path.parent().context("the path has no directory")?;
    let name = path.file_name().context("the path names no file")?;
    let directory = TrustedDirectory::open(parent, owner)?;
    let name = name.to_str().context("the file's name is no text")?;
    let text = directory.read(name, limit)?;
    text.with_context(|| format!("{} does not exist", path.display()))
}

#[derive(Debug)]
pub struct TrustedDirectory {
    directory: OwnedFd,
    owner: Owner,
}

impl TrustedDirectory {
    pub fn open(path: &Path, owner: Owner) -> Result<Self> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let open = || -> Result<OwnedFd> {
            let directory = openat(CWD, path, flags, Mode::empty())?;
            owner.vouches_for(&fstat(&directory)?, FileType::Directory)?;
            Ok(directory)
        };
        let directory = open().with_context(|| format!("cannot trust {}", path.display()))?;
        Ok(Self { directory, owner })
    }

    pub fn names(&self) -> Result<Vec<String>> {
        let entries = Dir::read_from(&self.directory).context("list the state directory")?;
        let names = entries.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()));
        names.collect()
    }

    /// The text of the file `name`, or `None` without one.
    pub fn read(&self, name: &str, limit: u64) -> Result<Option<String>> {
        // NONBLOCK keeps the open of a FIFO from waiting for its writer.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = match openat(&self.directory, name, flags, Mode::empty()) {
            Err(Errno::NOENT) => return Ok(None),
            file => file.with_context(|| format!("open {name}"))?,
        };
        (self.owner)
            .vouches_for(&fstat(&file)?, FileType::RegularFile)
            .with_context(|| format!("cannot trust {name}"))?;
        let mut text = String::new();
        let mut bounded = File::from(file).take(limit + 1);
        let length = bounded
            .read_to_string(&mut text)
            .with_context(|| format!("read {name}"))?;
        ensure!(
            u64::try_from(length)? <= limit,
            "{name} is larger than {limit} bytes"
        );
        Ok(Some(text))
    }

    /// Replace the file `name` so that a crash or power loss leaves either
    /// its old text or all of the new.
    pub fn replace(&self, name: &str, text: &[u8]) -> io::Result<()> {
        let staged = format!("{name}.new");
        match unlinkat(&self.directory, &staged, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => {}
            Err(error) => return Err(error.into()),
        }
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
        let mode = Mode::RUSR | Mode::WUSR;
        let mut file = File::from(openat(&self.directory, &staged, flags, mode)?);
        file.write_all(text)?;
        file.sync_all()?;
        renameat(&self.directory, &staged, &self.directory, name)?;
        rustix::fs::fsync(self.directory.as_fd())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
