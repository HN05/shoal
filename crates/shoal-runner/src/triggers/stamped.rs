//! Forge reads a firing makes before it takes the firing claim, so no other
//! firing waits for the forge. A firing of the same trigger between the reads
//! and the claim, or a request it took or gave back, may have acted on what
//! they saw, so the decision drops them.
use std::{collections::HashSet, future::Future};

use anyhow::{Result, bail};
use shoal_daemon_base::claims::Claim;
use shoal_forge_types::items::reference::ItemRef;

use super::{Configured, state};
use crate::Runner;

/// `trigger run` reads again this often while the trigger keeps changing
/// between its reads and its claim.
const READS: usize = 3;

/// Reads with the trigger's state before they began.
pub(super) struct Stamped<T> {
    stamp: Stamp,
    reads: T,
}

#[derive(PartialEq, Eq)]
struct Stamp {
    newest_run: Option<i64>,
    taken: HashSet<ItemRef>,
}

impl Runner {
    pub(super) async fn stamped<T>(
        &self,
        trigger: &Configured,
        reads: impl Future<Output = T>,
    ) -> Stamped<T> {
        Stamped {
            stamp: self.stamp(trigger),
            reads: reads.await,
        }
    }

    /// None once the trigger fired, or its taken requests changed, since the
    /// reads began.
    pub(super) fn fresh<T>(
        &self,
        _firing: &Claim,
        trigger: &Configured,
        stamped: Stamped<T>,
    ) -> Option<T> {
        (self.stamp(trigger) == stamped.stamp).then_some(stamped.reads)
    }

    /// Reads again while the trigger changes between the reads and the claim.
    pub(super) async fn claim_fresh<T, F>(
        &self,
        trigger: &Configured,
        read: impl Fn() -> F,
    ) -> Result<(Claim, T)>
    where
        F: Future<Output = Stamped<T>>,
    {
        for _ in 0..READS {
            let stamped = read().await;
            let firing = self.claim_firing().await?;
            if let Some(reads) = self.fresh(&firing, trigger, stamped) {
                return Ok((firing, reads));
            }
        }
        bail!(
            "{} kept firing while Shoal read the forge; run it again",
            trigger.label()
        )
    }

    fn stamp(&self, trigger: &Configured) -> Stamp {
        let (scope, name, stored) = (trigger.scope(), &trigger.name, self.store.state());
        Stamp {
            newest_run: state::newest_run(&stored, &scope, name),
            taken: state::consumptions::taken(&stored, &scope, name),
        }
    }
}
