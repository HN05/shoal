//! Files a release embeds, installed into a directory where another
//! release may have installed its own.
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

use super::atomic::{Permissions, ReplaceOptions, replace_atomically};

/// What installing embedded files changes below their directory: the files
/// that differ from the embedded ones, and the files of their extension
/// that no longer belong.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Installation {
    write: Vec<(&'static str, &'static str)>,
    remove: Vec<PathBuf>,
}

impl Installation {
    /// Compare `directory` with `files`, each a path below it and its text,
    /// changing nothing. A file ending in `extension` that `files` lacks
    /// goes.
    pub fn plan(
        directory: &Path,
        files: &[(&'static str, &'static str)],
        extension: &str,
    ) -> io::Result<Self> {
        let mut write = Vec::new();
        for &(file, text) in files {
            if installed(&directory.join(file))?.as_deref() != Some(text.as_bytes()) {
                write.push((file, text));
            }
        }
        let known: BTreeSet<&str> = files.iter().map(|(file, _)| *file).collect();
        let remove = (with_extension(directory, extension)?.into_iter())
            .filter(|file| !known.contains(file.to_string_lossy().as_ref()))
            .map(|file| directory.join(file))
            .collect();
        Ok(Self { write, remove })
    }

    pub fn is_empty(&self) -> bool {
        self.write.is_empty() && self.remove.is_empty()
    }

    /// Each file goes in place in one rename, so a process that loads the
    /// files meanwhile reads either release's file whole.
    pub fn apply(self, directory: &Path) -> io::Result<()> {
        for (file, text) in self.write {
            let path = directory.join(file);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let options = ReplaceOptions {
                permissions: Permissions::Mode(0o644),
                sync: false,
            };
            replace_atomically(&path, text.as_bytes(), options)?;
        }
        for path in self.remove {
            match fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
}

/// The bytes of an installed file, compared as bytes so that a file broken
/// into another encoding is replaced rather than refused.
fn installed(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The files ending in `extension` below `directory`, by their paths there.
fn with_extension(directory: &Path, extension: &str) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut pending = vec![directory.to_owned()];
    while let Some(directory_now) = pending.pop() {
        let entries = match fs::read_dir(&directory_now) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension() == Some(OsStr::new(extension))
                && let Ok(relative) = path.strip_prefix(directory)
            {
                found.push(relative.to_owned());
            }
        }
    }
    Ok(found)
}
