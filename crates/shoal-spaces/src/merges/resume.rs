use std::sync::Arc;

use anyhow::Result;

use super::operation::{self, Applied, Merging};
use super::steps::step_claim;
use crate::{Spaces, daemon::Daemon, log};

impl Spaces {
    pub async fn resume_merges(&self, daemon: &Arc<dyn Daemon>) {
        let merges = match operation::all(&self.store.state()) {
            Ok(merges) => merges,
            Err(error) => return log!("interrupted merges not read: {error:#}"),
        };
        for cut_off in merges.into_iter().filter(|cut_off| cut_off.claim.is_none()) {
            let id = cut_off.id;
            if let Err(error) = self.resume_merge(daemon, cut_off).await {
                log!("merge {id} not resumed: {error:#}");
            }
        }
    }

    async fn resume_merge(&self, daemon: &Arc<dyn Daemon>, cut_off: Merging) -> Result<()> {
        let facts = self.merge_facts(&cut_off).await?;
        let (id, workspace, record) = (cut_off.id, cut_off.workspace, cut_off.record);
        let restarted = (self.claims)
            .try_take_recorded(step_claim(), move |tx, claim| {
                operation::restart(tx, id, claim, &facts)
            })
            .await?;
        match restarted {
            None => {}
            Some((_, Applied::Ended(ending))) => {
                let resumed = super::record::MergeRecord {
                    resumed: true,
                    ..record
                };
                self.end_merge(&**daemon, &workspace, &resumed, ending)
                    .await;
            }
            Some((claim, Applied::Stands(resumed))) => {
                let caller = resumed.record.recorded_caller();
                (self.start_merge_worker(daemon, *resumed, claim, None, &caller)).await?;
            }
        }
        Ok(())
    }
}
