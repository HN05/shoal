//! How a fetch writes the copy of another machine's file it keeps here, and
//! how the daemon tells a copy nobody changed since from one the user did:
//! the fetch stamps the copy and its directory with one whole second, which
//! an edit in place moves from the file and a save that replaces the file
//! moves from the directory.
use std::{
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result};
use shoal_protocol::files::AttachedFile;

use crate::file_copies::in_writing;

/// The file in a copy's directory that a fetch writes until the whole copy
/// has come, then renames to the copy.
pub const FETCHING: &str = ".partial";

/// This machine's copy of another machine's `file`, which takes the bytes
/// written to it once [`Fetching::finish`] has them whole.
pub struct Fetching {
    out: File,
    partial: PathBuf,
    path: PathBuf,
}

impl Fetching {
    /// Start the copy of `file` in `directory`, where this machine keeps the
    /// copies of its space's files.
    pub fn create(directory: &Path, file: &AttachedFile) -> Result<Self> {
        let name = Path::new(&file.name)
            .file_name()
            .context("the file has no name")?;
        let parent = directory.join(file.id.to_string());
        std::fs::create_dir_all(&parent).with_context(|| format!("create {}", parent.display()))?;
        let partial = parent.join(FETCHING);
        let out =
            File::create(&partial).with_context(|| format!("create {}", partial.display()))?;
        let path = parent.join(name);
        Ok(Self { out, partial, path })
    }

    /// The copy's path, once it has every byte, stamped as fetched.
    pub fn finish(self) -> Result<PathBuf> {
        let path = self.path;
        std::fs::rename(&self.partial, &path)
            .with_context(|| format!("write {}", path.display()))?;
        stamp(&path).with_context(|| format!("stamp {}", path.display()))?;
        Ok(path)
    }
}

impl Write for Fetching {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (self.out.write(bytes)).map_err(|error| in_writing(&self.path, error))
    }

    fn flush(&mut self) -> io::Result<()> {
        (self.out.flush()).map_err(|error| in_writing(&self.path, error))
    }
}

pub fn stamp(copy: &Path) -> io::Result<()> {
    let directory = copy.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let stamp = UNIX_EPOCH + Duration::from_secs(now.as_secs());
    File::open(copy)?.set_modified(stamp)?;
    File::open(directory)?.set_modified(stamp)
}

pub fn is_as_fetched(directory: &Path) -> io::Result<bool> {
    let mut entries = std::fs::read_dir(directory)?;
    let (Some(copy), None) = (entries.next().transpose()?, entries.next()) else {
        return Ok(false);
    };
    if copy.file_name() == FETCHING {
        return Ok(false);
    }
    let stamped = std::fs::symlink_metadata(directory)?.modified()?;
    let whole_second = stamped
        .duration_since(UNIX_EPOCH)
        .is_ok_and(|since| since.subsec_nanos() == 0);
    Ok(whole_second && copy.metadata()?.modified()? == stamped)
}

#[cfg(test)]
mod tests;
