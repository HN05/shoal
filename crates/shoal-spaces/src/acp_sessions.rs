use crate::Spaces;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use shoal_protocol::paths::ACP_SESSIONS;

use crate::{imported_sessions::session_owners, log, shoal_dirs::remove_dir};

impl Spaces {
    pub async fn expire_acp_sessions(&self) -> Result<()> {
        let root = self.paths.state.join(ACP_SESSIONS);
        // List before reading the records: the wrapper creates a directory
        // only once its space's record exists.
        let listed = tokio::task::spawn_blocking({
            let root = root.clone();
            move || list(&root)
        })
        .await??;
        let owners = session_owners(&self.store.state());
        let unowned: Vec<_> = (listed.into_iter())
            .filter(|name| !owners.contains(name))
            .collect();
        if unowned.is_empty() {
            return Ok(());
        }
        log!("deleting the ACP session files of {}", unowned.join(", "));
        tokio::task::spawn_blocking(move || remove(&root, &unowned)).await?
    }
}

fn list(root: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(root) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.with_context(|| format!("list {}", root.display()))?,
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("list {}", root.display()))?;
        if entry.file_type()?.is_dir() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(names)
}

fn remove(root: &Path, names: &[String]) -> Result<()> {
    let failed: Vec<_> = (names.iter())
        .map(|name| root.join(name))
        .filter_map(|directory| remove_dir(&directory).err())
        .map(|error| format!("{error:#}"))
        .collect();
    ensure!(failed.is_empty(), "{}", failed.join("; "));
    Ok(())
}

#[cfg(test)]
mod tests;
