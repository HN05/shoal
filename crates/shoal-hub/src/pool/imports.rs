//! The spaces handed over that this machine imports as the hub asked. Its
//! claim of each holds an agent's slot until the space's agents start in
//! it, though a report may end the hub's grant while the import runs.
use std::{collections::HashSet, sync::Mutex};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{packages::Departure, pool::BidOutcome};

use super::claims::{self, Claimed, Taken, Work};
use crate::{Hub, daemon::Daemon, log};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Continued {
    Here,
    /// Its bid won it after giving up the bid's room, and none is left.
    NoRoom,
}

/// The imports of spaces handed over that this daemon run carries out.
#[derive(Default)]
pub(crate) struct Imports(Mutex<HashSet<SpaceId>>);

impl Imports {
    pub(super) fn runs(&self, space: &SpaceId) -> bool {
        self.0.lock().unwrap().contains(space)
    }

    fn begin(&self, space: &SpaceId) -> Importing<'_> {
        self.0.lock().unwrap().insert(space.clone());
        Importing {
            imports: self,
            space: space.clone(),
        }
    }
}

/// An import under way, until it is dropped.
struct Importing<'a> {
    imports: &'a Imports,
    space: SpaceId,
}

impl Drop for Importing<'_> {
    fn drop(&mut self) {
        self.imports.0.lock().unwrap().remove(&self.space);
    }
}

impl Hub {
    /// Continue here the space `space`, which left the machine named `from`
    /// for `departure` and which this machine `claimed` already or not, as
    /// the hub asks, then admit its agents into the slot a claim of a space
    /// this machine won holds, before the answer that ends the hub's grant.
    /// A win whose room was given up needs room again first.
    pub(crate) async fn continue_here(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        (from, departure, claimed): (&str, Departure, bool),
    ) -> Result<Continued> {
        let _importing = self.imports.begin(space);
        // The hub's call can come before this machine heard its bid won: a
        // restart after the import must still find the claim won.
        let arrived = claimed || daemon.spaces().find_space(space).await?.is_some();
        let live = self.holds.live();
        let id = space.clone();
        let expired = (self.store)
            .write(move |tx| Ok(claims::win_handover(tx, &id, arrived, &live)))
            .await?;
        if let Some(expired) = expired
            && !self.hold_handover(daemon, &expired).await?
        {
            return Ok(Continued::NoRoom);
        }
        (daemon.packages())
            .continue_handed_over(space, from, (departure, claimed))
            .await?;
        self.start_won_here(daemon, space).await?;
        Ok(Continued::Here)
    }

    /// Settle the `expired` claim of a space the hub has this machine
    /// continue. Returns whether the space may continue here: the hub placed
    /// it here whatever the bid came to, or admission has room for it again.
    async fn hold_handover(&self, daemon: &dyn Daemon, expired: &Claimed) -> Result<bool> {
        let space = &expired.space;
        match self.withdraw(daemon, space, expired.bid.as_ref()).await? {
            BidOutcome::Lost => {
                self.forget_claim(space).await?;
                Ok(true)
            }
            BidOutcome::Won { task, bid } => match self.take_grant(&task, bid.as_ref()).await? {
                Taken::Held(_) => Ok(true),
                Taken::Late if self.admit_late(daemon, &task).await? => Ok(true),
                Taken::Late | Taken::Returning => {
                    self.forget_claim(space).await?;
                    Ok(false)
                }
            },
        }
    }

    /// Admit the waiting agents of `space`, whose hand-over this machine
    /// won, into the slot its claim holds, and forget the claim once none
    /// waits: one that admission holds back keeps the slot until it starts.
    pub(super) async fn start_won_here(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        let started = match daemon.queue().start_won(space).await {
            Ok(started) => started,
            Err(error) => {
                log!(
                    "hub: the agents of space {space} did not start in its claim's slot: {error:#}"
                );
                false
            }
        };
        if started {
            let forgotten = space.clone();
            (self.store)
                .write(move |tx| {
                    if claims::work_of(&tx.state(), &forgotten) == Some(Work::Handover) {
                        claims::forget(tx, &forgotten);
                    }
                    Ok(())
                })
                .await?;
        }
        daemon.queue().wake_admission();
        Ok(())
    }
}
