use super::{Layout, Repositories, Repository, Staging, off_runtime};
use shoal_daemon_base::log;

impl Repositories {
    pub(in crate::seed) async fn purge_resets(&self) {
        for repo in self.list() {
            let layout = Layout::of(&repo);
            let slot = self.seeds.slot(&repo.id);
            let _reset = slot.reset.lock().await;
            let _reading = slot.snapshot().read().await;
            if layout.ensure_owned().is_ok() {
                purge(&repo, Staging::of(&layout)).await;
            }
        }
    }

    #[must_use = "Recheck free space after any purge attempt, even a partial deletion"]
    pub async fn purge_reset_on(&self, repo: &Repository, device: u64) -> bool {
        let slot = self.seeds.slot(&repo.id);
        let Ok(_reset) = slot.reset.try_lock() else {
            return false;
        };
        let Ok(_reading) = slot.snapshot().try_read() else {
            return false;
        };
        if let Some(staging) = self.leftover_staging(repo, device).await {
            purge(repo, staging).await;
            return true;
        }
        false
    }

    async fn leftover_staging(&self, repo: &Repository, device: u64) -> Option<Staging> {
        let layout = Layout::of(repo);
        let path = layout.root().to_owned();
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
