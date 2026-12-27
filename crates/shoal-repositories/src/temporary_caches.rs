//! The empty directories work gets in place of busy exclusive caches, which
//! go once its claim does.
use anyhow::{Result, ensure};
use shoal_core::{caches::Layout, fsutil::off_runtime};
use shoal_daemon_base::log;
use shoal_protocol::model::Repository;

use crate::{Repositories, daemon::Daemon};

impl Repositories {
    /// Delete the temporary directories of the claims that ended.
    pub async fn sweep_temporary_caches(&self, daemon: &dyn Daemon) -> Result<()> {
        let mut failed = Vec::new();
        for repo in self.list() {
            if let Err(error) = sweep(daemon, &repo).await {
                failed.push(format!("{}: {error:#}", repo.display_name()));
            }
        }
        ensure!(failed.is_empty(), "{}", failed.join("; "));
        Ok(())
    }
}

async fn sweep(daemon: &dyn Daemon, repo: &Repository) -> Result<()> {
    let layout = Layout::of(repo);
    // List before reading the claims: a claim's directories are only made
    // once it is recorded.
    let listed = off_runtime::run({
        let layout = layout.clone();
        move || layout.temporary_claims()
    });
    let mut ended = listed.await?;
    let claims = daemon.queue().cache_claims(&repo.id);
    ended.retain(|claim| !claims.contains(claim));
    off_runtime::run(move || {
        for claim in &ended {
            layout.remove_temporary(claim)?;
            log!("deleted the temporary caches of the ended claim {claim}");
        }
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests;
