#[cfg(target_os = "macos")]
pub(crate) mod code_signing;
pub mod control_group;
pub mod described;
pub(crate) mod directories;
pub mod executable;
pub mod execution;
pub mod identity;
pub mod load;
pub mod locks;
pub mod machine;
pub mod oom;
pub mod programs;
pub mod scoped;
#[cfg(target_os = "macos")]
mod sysctl;
pub mod tier;
pub mod tty;
pub mod usage;
pub mod work_slice;

use anyhow::{Context, Result};
use directories::WorkingDirectory;
use identity::Identity;
use std::{path::Path, time::Duration};

/// The process ID `raw` as `rustix` takes it: `None` for 0, which names no
/// single process, and for an ID beyond the system's range.
pub(crate) fn pid(raw: u32) -> Option<rustix::process::Pid> {
    rustix::process::Pid::from_raw(i32::try_from(raw).ok()?)
}

const OWN_GIT_END: Duration = Duration::from_secs(60);

/// [`in_directory_besides`], excluding no process.
pub async fn in_directory(root: &Path) -> Result<Vec<String>> {
    in_directory_besides(root, std::future::ready(Ok(Vec::new()))).await
}

/// The processes using the directory other than those `excluded` names,
/// which is read after they are listed: a process started meanwhile that
/// it covers is among them, and one known to have exited since no longer
/// uses the directory. The Git commands this process runs there end first.
pub async fn in_directory_besides(
    root: &Path,
    excluded: impl Future<Output = Result<Vec<u32>>>,
) -> Result<Vec<String>> {
    let users = users_after_own_git(root).await?;
    let excluded = excluded.await?;
    let mut found = Vec::new();
    for (pid, name) in users {
        if excluded.contains(&pid) || identity::capture(pid)?.is_none() {
            continue;
        }
        found.push(format!("{name} (PID {pid})"));
    }
    Ok(found)
}

/// The processes using the directory once the Git commands this process
/// runs there, such as the daemon's status reads, and what they started
/// have ended; those still running after [`OWN_GIT_END`] count.
async fn users_after_own_git(root: &Path) -> Result<Vec<(u32, String)>> {
    let deadline = tokio::time::Instant::now() + OWN_GIT_END;
    loop {
        let users = DirectoryUsers::default();
        let found = users.of(root).await?;
        let own = users.own_git(&found).await?;
        if own.is_empty() || tokio::time::Instant::now() >= deadline {
            return Ok(found);
        }
        identity::exited_by(&own, deadline).await;
    }
}

/// The working directories of this user's processes other than this one,
/// listed on the first read and reused by every later one, so a sweep over
/// many directories scans once.
#[derive(Default)]
pub struct DirectoryUsers {
    listed: tokio::sync::OnceCell<Vec<WorkingDirectory>>,
}

impl DirectoryUsers {
    pub async fn activity_except(&self, root: &Path, excluded: &[u32]) -> Result<Vec<String>> {
        self.activity_excluding(root, |process| excluded.contains(&process.pid))
            .await
    }

    pub async fn activity_excluding(
        &self,
        root: &Path,
        excluded: impl Fn(&Identity) -> bool,
    ) -> Result<Vec<String>> {
        let users = self.of(root).await?;
        let own = self.own_git(&users).await?;
        let mut active = Vec::new();
        for (pid, name) in users {
            let Some(process) = identity::capture(pid)? else {
                continue;
            };
            if excluded(&process) || own.contains(&process) {
                continue;
            }
            active.push(format!("{name} (PID {pid})"));
        }
        Ok(active)
    }

    async fn of(&self, root: &Path) -> Result<Vec<(u32, String)>> {
        let listed = self.listed.get_or_try_init(working_directories).await?;
        let root = std::fs::canonicalize(root)?;
        Ok(listed
            .iter()
            .filter(|process| process.path.starts_with(&root))
            .map(|process| (process.pid, process.name.clone()))
            .collect())
    }

    async fn own_git(&self, users: &[(u32, String)]) -> Result<Vec<Identity>> {
        let listed = self.listed.get_or_try_init(working_directories).await?;
        let mut own = Vec::new();
        for (pid, _) in users {
            let Some(child) = identity::own_child_above(*pid) else {
                continue;
            };
            let git = listed
                .iter()
                .any(|process| process.pid == child && process.name == "git");
            if git && let Some(identity) = identity::capture(*pid)? {
                own.push(identity);
            }
        }
        Ok(own)
    }
}

async fn working_directories() -> Result<Vec<WorkingDirectory>> {
    tokio::task::spawn_blocking(directories::working_directories)
        .await
        .context("working directory listing worker failed")?
}

#[cfg(test)]
mod tests;
