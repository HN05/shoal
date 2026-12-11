//! Where the daemon may write skills: a development build leaves the user's
//! files to the installed Shoal, so it writes only below a temporary home.
use std::{
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    Anywhere,
    Below(PathBuf),
    Nowhere,
}

impl Reach {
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

    pub(crate) fn writes(&self) -> bool {
        *self != Self::Nowhere
    }

    pub(crate) fn allows(&self, real: &Path) -> bool {
        match self {
            Self::Anywhere => true,
            Self::Below(home) => real.starts_with(home),
            Self::Nowhere => false,
        }
    }
}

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
