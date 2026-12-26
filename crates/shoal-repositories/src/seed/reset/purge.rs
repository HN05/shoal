use super::{Layout, Repositories, Repository, Staging, off_runtime};
use crate::seed::{SeedDir, state::SeedKey};
use shoal_daemon_base::log;

impl Repositories {
    pub(in crate::seed) async fn purge_resets(&self) {
        for repo in self.list() {
            for layout in seed_layouts(&repo).await {
                let slot = self.seed_slot(&repo, &layout);
                let _reset = slot.reset.lock().await;
                let _reading = slot.read_snapshot().await;
                if layout.ensure_owned().is_ok() {
                    purge(&repo, Staging::of(&layout)).await;
                }
            }
        }
    }

    #[must_use = "Recheck free space after any purge attempt, even a partial deletion"]
    pub async fn purge_reset_on(&self, repo: &Repository, device: u64) -> bool {
        let mut purged = false;
        for layout in seed_layouts(repo).await {
            let Some(cache) = layout.cache() else {
                continue;
            };
            let slot = self.seeds.slot(&SeedKey::new(&repo.id, cache));
            let Ok(_reset) = slot.reset.try_lock() else {
                continue;
            };
            let Some(_reading) = slot.try_read_snapshot() else {
                continue;
            };
            if let Some(staging) = self.leftover_staging(repo, &layout, device).await {
                purge(repo, staging).await;
                purged = true;
            }
        }
        purged
    }

    async fn leftover_staging(
        &self,
        repo: &Repository,
        layout: &Layout,
        device: u64,
    ) -> Option<Staging> {
        let (layout, path) = (layout.clone(), layout.root().to_owned());
        let check = off_runtime::run(move || Staging::leftover(&layout, device));
        match self
            .file_access
            .checked(&self.notifications, &path, check)
            .await
        {
            Ok(staging) => staging,
            Err(error) => {
                log!(
                    "could not check reset staging for {}: {error:#}",
                    repo.display_name()
                );
                None
            }
        }
    }
}

/// The repository's seeds of named caches, none where they cannot be listed.
async fn seed_layouts(repo: &Repository) -> Vec<Layout> {
    let seeds = SeedDir::of(repo);
    let caches = off_runtime::run(move || seeds.caches()).await;
    (caches.unwrap_or_default().iter())
        .map(|cache| Layout::of(repo, cache))
        .collect()
}

async fn purge(repo: &Repository, staging: Staging) {
    if let Err(error) = staging.purge().await {
        log!(
            "could not purge reset staging for {}: {error:#}",
            repo.display_name()
        );
    }
}

#[cfg(test)]
mod tests;
