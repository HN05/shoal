//! The spaces handed over that this machine imports as the hub asked. Its
//! claim of each holds an agent's slot until the space's agents start in
//! it, though a report may end the hub's grant while the import runs.
use std::{collections::HashSet, sync::Mutex};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::packages::Departure;

use super::claims::{self, Work};
use crate::{Hub, daemon::Daemon, log};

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
    pub(crate) async fn continue_here(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        (from, departure, claimed): (&str, Departure, bool),
    ) -> Result<()> {
        let _importing = self.imports.begin(space);
        // The hub's call can come before this machine heard its bid won: a
        // restart after the import must still find the claim won.
        let id = space.clone();
        (self.store)
            .write(move |tx| {
                claims::win_handover(tx, &id);
                Ok(())
            })
            .await?;
        (daemon.packages())
            .continue_handed_over(space, from, (departure, claimed))
            .await?;
        self.start_won_here(daemon, space).await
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
            self.maybe_kept.forget(space).await;
        }
        daemon.queue().wake_admission();
        Ok(())
    }
}
