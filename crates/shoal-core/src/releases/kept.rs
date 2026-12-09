use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use anyhow::Result;

use super::lease::Release;
use crate::fsutil::FileIdentity;

pub(super) struct Kept {
    pub(super) current: io::Result<Option<String>>,
    /// A program a wrapper started from its copy runs from it without its
    /// lock.
    pub(super) running: Vec<PathBuf>,
}

impl Kept {
    pub(super) fn now() -> Result<Self> {
        Ok(Self {
            current: installed_copy(),
            running: crate::process::identity::programs()?,
        })
    }

    pub(super) fn keeps(&self, name: &str, copy: &Path) -> bool {
        matches!(&self.current, Ok(Some(current)) if current == name)
            || self.running.iter().any(|program| program.starts_with(copy))
    }
}

/// Naming the copy reads the whole program, so the name is remembered while the
/// file stays the same.
fn installed_copy() -> io::Result<Option<String>> {
    static NAMED: Mutex<Option<(FileIdentity, Option<String>)>> = Mutex::new(None);
    let installed = fs::canonicalize(crate::process::executable::invoked_executable()?)?;
    let identity = FileIdentity::of(&installed)?;
    let mut named = NAMED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((known, name)) = named.as_ref()
        && *known == identity
    {
        return Ok(name.clone());
    }
    let name = Release::of(&installed)?.map(|release| release.name);
    *named = Some((identity, name.clone()));
    Ok(name)
}
