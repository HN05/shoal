//! Deleting the devices no lease has used for a while.
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use shoal_protocol::sim::Simulator;

use super::simctl;
use crate::{Leases, time::UnixTime};

impl Leases {
    /// Expiry bounds both storage and file count. Compatible devices can be
    /// reused during the grace period.
    pub async fn expire_simulators(&self) -> Result<()> {
        let Some(_guard) = self.gates.try_lock_simulators() else {
            return Ok(());
        };
        let idle_seconds = self.config.current().machine.simulators.idle_seconds;
        let idle_for = Duration::from_secs(idle_seconds);
        let now = UnixTime::now();
        let idle: Vec<Simulator> = (self.list_simulators(None).into_iter())
            .filter(|sim| {
                sim.workspace_id.is_none() && now.duration_since(sim.last_used) >= idle_for
            })
            .collect();
        if idle.is_empty() {
            return Ok(());
        }
        let inventory = simctl::inventory().await?;
        try_each(idle, |mut sim| {
            let inventory = &inventory;
            async move {
                let deleted = self.delete_listed_sim(&mut sim, inventory).await;
                deleted.with_context(|| format!("idle simulator {} kept", sim.id))
            }
        })
        .await
    }
}

/// Attempt every item in turn, so one that fails keeps none after it, and
/// report the failures together.
async fn try_each<T, F>(items: Vec<T>, mut attempt: impl FnMut(T) -> F) -> Result<()>
where
    F: Future<Output = Result<()>>,
{
    let mut failures = Vec::new();
    for item in items {
        if let Err(error) = attempt(item).await {
            failures.push(format!("{error:#}"));
        }
    }
    ensure!(failures.is_empty(), "{}", failures.join("; "));
    Ok(())
}

#[cfg(test)]
mod tests;
