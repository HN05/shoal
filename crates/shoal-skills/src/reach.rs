//! Where the daemon may write skills: a development build leaves the user's
//! files to the installed Shoal, so it writes only below a temporary home.
use std::{
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Any directory: a release build, or a development build told to
    /// change user files.
    Anywhere,
    /// Only directories below this real path, a development build's
    /// temporary home.
    Below(PathBuf),
    /// No directory: a development build in the user's own home.
    Nowhere,
}

impl Reach {
    /// Where this build may write skills for a daemon whose home is `home`.
    pub(crate) fn of(home: &Path) -> Self {
        if shoal_core::build::changes_user_files() {
            Self::Anywhere
        } else if shoal_core::build::changes_files_under(home) {
            // A home that does not resolve leaves nothing to write below.
            std::fs::canonicalize(home).map_or(Self::Nowhere, Self::Below)
        } else {
            Self::Nowhere
        }
    }

    /// Whether a pass writes anything.
    pub(crate) fn writes(&self) -> bool {
        *self != Self::Nowhere
    }

    /// Whether a pass may write the directory whose real path is `real`.
    pub(crate) fn allows(&self, real: &Path) -> bool {
        match self {
            Self::Anywhere => true,
            Self::Below(home) => real.starts_with(home),
            Self::Nowhere => false,
        }
    }
}

/// The real path `path` has, or would have once created: its deepest
/// existing ancestor resolved, links included, with the rest of it.
pub(crate) fn resolved(path: &Path) -> Result<PathBuf> {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        match std::fs::canonicalize(existing) {
            Ok(real) => {
                return Ok(missing
                    .iter()
                    .rev()
                    .fold(real, |real, name| real.join(name)));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
                    return Err(error).with_context(|| format!("resolve {}", path.display()));
                };
                missing.push(name);
                existing = parent;
            }
            Err(error) => return Err(error).with_context(|| format!("resolve {}", path.display())),
        }
    }
}

#[cfg(test)]
mod tests;
