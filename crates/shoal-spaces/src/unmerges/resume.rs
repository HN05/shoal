use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::Caller;

use super::operation::{self, Applied, Unmerging};
use super::start::step_claim;
use crate::{Spaces, daemon::Daemon, log};

impl Spaces {
    pub async fn resume_unmerges(&self, daemon: &Arc<dyn Daemon>) {
        let unmerges = match operation::all(&self.store.state()) {
            Ok(unmerges) => unmerges,
            Err(error) => return log!("interrupted unmerges not read: {error:#}"),
        };
        for cut_off in unmerges
            .into_iter()
            .filter(|cut_off| cut_off.claim.is_none())
        {
            let id = cut_off.id;
            if let Err(error) = self.resume_unmerge(daemon, cut_off).await {
                log!("unmerge {id} not resumed: {error:#}");
            }
        }
    }

    async fn resume_unmerge(&self, daemon: &Arc<dyn Daemon>, cut_off: Unmerging) -> Result<()> {
        let default = self.unmerge_default_commit(&**daemon, &cut_off).await?;
        let id = cut_off.id;
        let restarted = (self.claims)
            .try_take_recorded(step_claim(), move |tx, claim| {
                operation::restart(tx, id, claim, default.as_ref())
            })
            .await?;
        match restarted {
            None => {}
            Some((
                _,
                Applied::Ended {
                    record,
                    workspace,
                    ending,
                },
            )) => {
                self.end_unmerge(&**daemon, workspace, &record, ending)
                    .await;
            }
            Some((claim, Applied::Stands(resumed))) => {
                let caller = Caller::of_space(resumed.record.scope.clone());
                let unmerge = (resumed.id, resumed.workspace.clone());
                (self.start_unmerge_worker(daemon, unmerge, claim, None, &caller)).await?;
            }
        }
        Ok(())
    }
}
