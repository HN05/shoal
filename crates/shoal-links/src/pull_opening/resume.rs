use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_daemon_base::log;

use super::operation::{self, PullOpening, Stepped};
use crate::{Links, daemon::Daemon};

impl Links {
    /// Resume each PR opening an earlier daemon run left unfinished, from
    /// the state it recorded, with a new worker that acts with the scope
    /// of the space that asked for it, in the daemon's environment. One
    /// that fails is logged, and the others go on.
    pub async fn resume_pull_openings(self: &Arc<Self>, daemon: Arc<dyn Daemon>) {
        let openings = match operation::all(&self.store.state()) {
            Ok(openings) => openings,
            Err(error) => return log!("interrupted PR openings not read: {error:#}"),
        };
        for opening in openings.into_iter().filter(|opening| !opening.claimed) {
            let id = opening.id;
            if let Err(error) = self.resume_pull_opening(daemon.clone(), opening).await {
                log!("PR opening {id} not resumed: {error:#}");
            }
        }
    }

    /// Resume `opening` under a claim of this run, once its write re-reads
    /// it and finds it still unclaimed.
    async fn resume_pull_opening(
        self: &Arc<Self>,
        daemon: Arc<dyn Daemon>,
        opening: PullOpening,
    ) -> Result<()> {
        let id = opening.id;
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [format!("pull-opening:{id}")]);
        let restarted = (self.claims)
            .try_take_recorded(wanted, move |tx, claim| {
                operation::restart(tx, id, claim.into())
            })
            .await?;
        let Some((claim, (opening, stepped))) = restarted else {
            return Ok(());
        };
        if let Stepped::Ended { record, ending } = stepped {
            drop(claim);
            super::finish::ended(&*daemon, &record, ending).await;
            return Ok(());
        }
        let caller = Caller::of_space(opening.record.scope.clone());
        let workspace = &opening.record.workspace;
        (self.start_pull_opening_worker(daemon, id, claim, workspace, (None, &caller)))
            .await
            .map(drop)
    }
}
