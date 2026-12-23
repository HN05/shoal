//! Copies of a space's attached files that a caller writes into a
//! directory it chooses.
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use shoal_protocol::files::AttachedFile;
use tempfile::NamedTempFile;

/// Where each file goes in `directory`, by its name. Refuses two files of
/// one name, and unless `overwrite`, a path that exists, which the caller
/// replaces with `overwriting`, such as `--force`.
pub fn destinations<'a>(
    files: &'a [AttachedFile],
    directory: &Path,
    overwrite: bool,
    overwriting: &str,
) -> Result<Vec<(&'a AttachedFile, PathBuf)>> {
    let mut copies: Vec<(&AttachedFile, PathBuf)> = Vec::with_capacity(files.len());
    for file in files {
        let name = Path::new(&file.name)
            .file_name()
            .with_context(|| format!("{} names no file", file.name))?;
        let path = directory.join(name);
        ensure!(
            !copies.iter().any(|(_, taken)| *taken == path),
            "two files are named {}; name each by its record ID",
            file.name
        );
        ensure!(
            overwrite || !path.exists(),
            "{} exists; pass {overwriting} to overwrite it",
            path.display()
        );
        copies.push((file, path));
    }
    Ok(copies)
}

/// A copy at `path`, which takes the bytes written to it once
/// [`Copying::finish`] has them whole.
pub struct Copying {
    partial: NamedTempFile,
    path: PathBuf,
    overwrite: bool,
}

impl Copying {
    pub fn create(path: &Path, overwrite: bool) -> Result<Self> {
        let directory = path.parent().context("a copy has a directory")?;
        let partial = NamedTempFile::new_in(directory)
            .with_context(|| format!("create a file in {}", directory.display()))?;
        let path = path.to_path_buf();
        Ok(Self {
            partial,
            path,
            overwrite,
        })
    }

    pub fn finish(self) -> Result<PathBuf> {
        // A file that appeared since `destinations` looked stays.
        let persisted = match self.overwrite {
            true => self.partial.persist(&self.path),
            false => self.partial.persist_noclobber(&self.path),
        };
        persisted.with_context(|| format!("write {}", self.path.display()))?;
        Ok(self.path)
    }
}

impl Write for Copying {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (self.partial.write(bytes)).map_err(|error| in_writing(&self.path, error))
    }

    fn flush(&mut self) -> io::Result<()> {
        (self.partial.flush()).map_err(|error| in_writing(&self.path, error))
    }
}

/// `error` as it failed to write the file at `path`.
pub(crate) fn in_writing(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests;
