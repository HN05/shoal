use std::sync::Arc;

use anyhow::Result;
use shoal_protocol::protocol::operations::Failure;

use super::decide::Ending;
use super::operation::{self, Preparing, Restarted};
use super::steps::step_claim;
use crate::{Spaces, daemon::Daemon, log};

impl Spaces {
    /// Recover each preparation an earlier daemon run left unfinished,
    /// from the step it recorded, with a new operation whose workers act as
    /// its first one did. One that fails, as it recovers or later, is told
    /// to its workspace's coordinator, and the others go on.
    pub async fn resume_preparations(&self, daemon: &Arc<dyn Daemon>) {
        let preparations = match operation::all(&self.store.state()) {
            Ok(preparations) => preparations,
            Err(error) => return log!("interrupted preparations not read: {error:#}"),
        };
        let cut_off = (preparations.into_iter()).filter(|cut_off| cut_off.claim.is_none());
        for cut_off in cut_off {
            let workspace = cut_off.workspace.clone();
            let worktree = cut_off.record.worktree.clone();
            if let Err(error) = self.resume_preparation(daemon, cut_off).await {
                let message = format!("{error:#}");
                let failure = Failure::Failed { message };
                let prepared = (&workspace, worktree.as_ref());
                (self.tell_preparation_failure(&**daemon, prepared, &failure)).await;
            }
        }
    }

    /// Recover `cut_off` under a claim of this run, once its write re-reads
    /// it and finds it still unclaimed. No caller follows its operation,
    /// so its workspace's coordinator hears of its failure.
    async fn resume_preparation(&self, daemon: &Arc<dyn Daemon>, cut_off: Preparing) -> Result<()> {
        let (id, workspace, worktree) = (cut_off.id, cut_off.workspace, cut_off.record.worktree);
        let prepared = (&workspace, worktree.as_ref());
        let agent_taken = self.workspace_agent_taken(&**daemon, &workspace).await;
        let restarted = (self.claims)
            .try_take_recorded(step_claim(), move |tx, claim| {
                operation::restart(tx, id, claim, agent_taken)
            })
            .await?;
        match restarted {
            None | Some((_, Restarted::Ended(Ending::Prepared))) => {}
            Some((_, Restarted::Ended(Ending::Failed(failure)))) => {
                (self.tell_preparation_failure(&**daemon, prepared, &failure)).await;
            }
            Some((claim, Restarted::Resumed(preparing))) => {
                let caller = preparing.record.recorded_caller();
                let starting = self.start_preparation_worker(daemon, *preparing, claim, &caller);
                self.report_preparation_failure(daemon, prepared, &starting.await?);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
