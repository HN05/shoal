#[cfg(target_os = "linux")]
pub(super) use super::linux::observations::observe_all;
#[cfg(target_os = "macos")]
use super::{
    Runs, listed,
    marks::{Observed, observe, observe_elevated},
};
use super::{attribution::Inventory, owners::Owners, platform::Subreaper};
#[cfg(target_os = "macos")]
use crate::protocol::timing;
use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;
use std::sync::Arc;

/// What inventories remember between them: who owned the processes they
/// attributed, the spaces whose members they found, and what adopts this
/// user's orphans. The daemon keeps one for its life, which every inventory it
/// takes consults and updates; a clone shares it.
#[derive(Clone, Default)]
pub struct Inventories(Arc<Memory>);

#[derive(Default)]
struct Memory {
    owners: Owners,
    spaces: Arc<Owners<SpaceId>>,
    /// Inventories that update the memory take turns, so each one lists and
    /// reads processes after every reading recorded before it.
    turn: Arc<tokio::sync::Mutex<()>>,
    subreaper: Subreaper,
}

impl Inventories {
    pub(super) fn spaces(&self) -> Arc<Owners<SpaceId>> {
        self.0.spaces.clone()
    }

    pub(super) async fn inventory<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Inventory<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let memory = self.0.clone();
        let turn = memory.turn.clone().lock_owned().await;
        let subreaper = memory.subreaper.current().await?;
        tokio::task::spawn_blocking(move || {
            let _turn = turn;
            let mut inventory = Inventory::new(&memory.owners);
            observe_all(|mut process| {
                process.lineage.note_subreaper(subreaper);
                let pid = process.lineage.identity.pid;
                inventory.observed.insert(pid, process);
            })
            .context("process inventory failed")?;
            read(&inventory)
        })
        .await
        .context("process inventory worker failed")?
    }
}

#[cfg(target_os = "macos")]
pub(super) fn observe_all(mut record: impl FnMut(Observed)) -> Result<()> {
    let processes = listed()?;
    let deadline = std::time::Instant::now() + timing::PROCESS_SETTLE_TIMEOUT;
    for process in processes {
        let observed = match process.runs {
            Runs::AsUser => observe(process.pid, deadline)?,
            Runs::Elevated => observe_elevated(process.pid)?,
        };
        if let Some(observed) = observed {
            record(observed);
        }
    }
    Ok(())
}
