use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::{Context as _, Result, ensure};

use super::{LOCK, Releases, TEMPORARY, kept::Kept};

const ABANDONED: Duration = Duration::from_secs(60 * 60);

struct Unlocked {
    name: String,
    path: PathBuf,
    lock: File,
}

impl Releases {
    pub fn sweep(&self, now: SystemTime) -> Result<Vec<String>> {
        self.sweep_keeping(now, Kept::now)
    }

    pub(super) fn sweep_keeping(
        &self,
        now: SystemTime,
        kept: impl FnOnce() -> Result<Kept>,
    ) -> Result<Vec<String>> {
        let Some(entries) = self.entries()? else {
            return Ok(Vec::new());
        };
        let (temporary, copies): (Vec<_>, Vec<_>) = entries
            .into_iter()
            .partition(|(name, _)| name.starts_with(TEMPORARY));
        let mut failures = Failures::default();
        for (name, path) in temporary {
            failures.note(&name, remove_abandoned(&path, now));
        }
        let unlocked: Vec<_> = copies
            .into_iter()
            .filter_map(|(name, path)| {
                let lock = failures.note(&name, lock_unused(&path)).flatten()?;
                Some(Unlocked { name, path, lock })
            })
            .collect();
        let removed = match unlocked.is_empty() {
            true => Vec::new(),
            false => self.remove_unkept(unlocked, kept(), &mut failures),
        };
        failures.into_result()?;
        Ok(removed)
    }

    /// A copy of the installed release that could not be named goes, since the
    /// next wrapper copies it again.
    fn remove_unkept(
        &self,
        unlocked: Vec<Unlocked>,
        kept: Result<Kept>,
        failures: &mut Failures,
    ) -> Vec<String> {
        let kept = match kept {
            Ok(kept) => kept,
            Err(error) => {
                failures.push("what keeps copies", &format!("{error:#}"));
                return Vec::new();
            }
        };
        if let Err(error) = &kept.current {
            failures.push("the installed release", error);
        }
        unlocked
            .into_iter()
            .filter(|copy| !kept.keeps(&copy.name, &copy.path))
            .filter_map(|copy| {
                failures
                    .note(&copy.name, self.remove(copy.path, copy.lock))
                    .map(|()| copy.name)
            })
            .collect()
    }

    /// Entries are keyed by resolved path, which the programs processes run are
    /// named by.
    fn entries(&self) -> Result<Option<Vec<(String, PathBuf)>>> {
        let root = match fs::canonicalize(&self.root) {
            Ok(root) => root,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("resolve {}", self.root.display()));
            }
        };
        let list = || -> io::Result<Vec<(String, PathBuf)>> {
            fs::read_dir(&root)?
                .map(|entry| {
                    let path = entry?.path();
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    Ok((name.into_owned(), path))
                })
                .collect()
        };
        list()
            .map(Some)
            .with_context(|| format!("list {}", root.display()))
    }

    fn remove(&self, copy: PathBuf, lock: File) -> io::Result<()> {
        // Moved aside while locked, so a wrapper waiting for the lock finds
        // its copy gone instead of locking one being deleted.
        let removing = self
            .root
            .join(format!("{TEMPORARY}{}", uuid::Uuid::new_v4()));
        fs::rename(copy, &removing)?;
        drop(lock);
        fs::remove_dir_all(&removing)
    }
}

fn lock_unused(copy: &Path) -> io::Result<Option<File>> {
    let lock = match File::open(copy.join(LOCK)) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

#[derive(Default)]
struct Failures(Vec<String>);

impl Failures {
    fn note<T>(&mut self, name: &str, result: io::Result<T>) -> Option<T> {
        result.map_err(|error| self.push(name, &error)).ok()
    }

    fn push(&mut self, name: &str, error: &dyn std::fmt::Display) {
        self.0.push(format!("{name}: {error}"));
    }

    fn into_result(self) -> Result<()> {
        ensure!(self.0.is_empty(), "{}", self.0.join("; "));
        Ok(())
    }
}

fn remove_abandoned(path: &Path, now: SystemTime) -> io::Result<()> {
    let modified = fs::symlink_metadata(path)?.modified()?;
    if now.duration_since(modified).unwrap_or_default() < ABANDONED {
        return Ok(());
    }
    fs::remove_dir_all(path)
}

#[cfg(test)]
pub(super) mod tests;
