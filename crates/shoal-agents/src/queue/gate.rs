//! Orders admission passes against each other and against what changes the
//! entries they read, such as a start, a cancel or a shutdown's suspension.
use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};

use crate::{Agents, log};

impl Agents {
    pub async fn claim_admission(&self) -> Result<Claim> {
        self.claims
            .take(Wanted::sole(ClaimKind::QueueAdmission))
            .await
    }

    /// It claims the gate, so an admission pass already past its check finishes
    /// first. A gate the store cannot claim suspends all the same, since
    /// holding admission back is the safe side.
    pub async fn suspend_queue(&self, suspended: bool) {
        let _gate = self.claim_admission().await.inspect_err(|error| {
            log!("agent queue suspended without its gate: {error:#}");
        });
        self.agent_queue.set_suspended(suspended);
    }
}

#[cfg(test)]
mod tests;
