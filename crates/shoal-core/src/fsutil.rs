pub use shoal_protocol::executions::FileIdentity;
use std::{fs, io, path::Path};

pub mod atomic;
pub mod copy;
pub mod current_dir;
pub mod descriptors;
pub mod disk_space;
pub mod executables;
pub mod home;
pub mod marked_dirs;
pub mod off_runtime;
pub mod subvolume;

/// Read UTF-8 text; only a missing file is treated as absent.
pub fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether `a` and `b` name one directory, through symlinks when both exist.
pub fn same_directory(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (fs::canonicalize(a), fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

#[cfg(test)]
pub(crate) mod tests;
