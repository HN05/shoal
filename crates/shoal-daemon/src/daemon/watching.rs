//! The saved watches as the daemon serves them: the interfaces it
//! implements for `shoal-watches`.
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::{self, About, NewAlert};
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::{AlertKind, MarkedAlert};
use shoal_resolver::daemon as resolver;
use shoal_selectors::{Root, Selector};
use shoal_store::{State, Write};
use shoal_watches::daemon::{Agents, Daemon, Entities, Place, Reads, Records, Roots, Wanted};
use shoal_watches::identity::Identity;

use super::Manager;

mod reading;

pub(super) async fn run(manager: Arc<Manager>) {
    let watches = manager.watches.clone();
    watches.keep(Arc::new(Watched(manager))).await;
}

/// Who reads for the watches of `owner`.
pub(super) fn reader(owner: &SpaceId) -> Caller {
    match owner.is_root() {
        true => Caller::root().clone(),
        false => Caller::of_space(owner.clone()),
    }
}

/// The daemon as the watches read it.
pub(crate) struct Watched(pub(crate) Arc<Manager>);

/// What the watches read and write of other subsystems in their own
/// transactions.
pub(crate) struct WatchRecords;

impl Records for WatchRecords {
    fn is_done(&self, state: &State, id: &SpaceId) -> bool {
        shoal_spaces::spaces::done::is_done(state, id)
    }

    fn offer(
        &self,
        tx: &Write<'_>,
        owner: &SpaceId,
        message: String,
    ) -> Result<Option<MarkedAlert>> {
        let alert = NewAlert::shoal(AlertKind::WatchChanged, About::default(), message);
        let id = match owner.is_root() {
            true => alerts::insert(tx, None, &alert, false)?,
            false => {
                let records = &super::agent_service::AgentRecords;
                match super::messages::offer_in(tx, records, owner, &alert, false)? {
                    Ok(queued) => queued.id,
                    Err(_) => return Ok(None),
                }
            }
        };
        alerts::marked(&tx.state(), id).map(Some)
    }
}

impl Daemon for Watched {
    fn entities(&self) -> &dyn Entities {
        self
    }

    fn roots(&self) -> &dyn Roots {
        self
    }

    fn agents(&self) -> &dyn Agents {
        self
    }
}

impl Agents for Watched {
    fn announce(&self, owner: &SpaceId) {
        match owner.is_root() {
            true => self.0.notifications.recorded(),
            false => self.0.signals.wake(super::signals::Wake::Messages.into()),
        }
    }
}

impl Entities for Watched {
    fn read<'a>(
        &'a self,
        owner: &'a SpaceId,
        wanted: Vec<Wanted>,
        untold: Vec<Identity>,
    ) -> BoxFuture<'a, Reads> {
        Box::pin(reading::read(&self.0, owner, wanted, untold))
    }
}

impl Roots for Watched {
    fn identify(&self, root: Root) -> BoxFuture<'_, Result<Identity>> {
        Box::pin(async move {
            let unknown = || format!("{} names nothing here", Selector::from(root));
            Ok(match root {
                Root::Space(number) => {
                    let found = resolver::Spaces::numbered(&*self.0, number).await?;
                    Identity::Space {
                        id: found.with_context(unknown)?.id,
                    }
                }
                Root::Machine(number) => {
                    let found = resolver::Machines::numbered(&*self.0, number).await?;
                    Identity::Machine {
                        id: found.with_context(unknown)?.id,
                    }
                }
                Root::ThisMachine => Identity::Machine {
                    id: resolver::Machines::here(&*self.0).await?,
                },
                Root::Repository(number) => {
                    let found = resolver::Repositories::numbered(&*self.0, number).await?;
                    Identity::Repository {
                        id: found.with_context(unknown)?.id,
                    }
                }
                Root::Alert(number) => {
                    let state = self.0.store.state();
                    let kept = alerts::every(&state)
                        .into_iter()
                        .find(|kept| kept.id.unsigned_abs() == number);
                    Identity::Alert {
                        seq: kept.with_context(unknown)?.seq,
                    }
                }
            })
        })
    }

    fn place<'a>(&'a self, root: &'a Identity) -> BoxFuture<'a, Place> {
        Box::pin(async move {
            match self.0.found(root).await {
                Ok(Some(root)) => Place::At(root),
                Ok(None) => Place::Gone,
                Err(_) => Place::Unknown,
            }
        })
    }
}

impl Manager {
    /// Where `root` is now; none once it is gone, and an error while that
    /// cannot be told.
    async fn found(&self, root: &Identity) -> Result<Option<Root>> {
        Ok(match root {
            Identity::Space { id } => self.numbered_space(id).await?.map(Root::Space),
            Identity::Machine { id } => {
                let machines = resolver::Machines::machines(self).await?;
                let found = machines.into_iter().find(|machine| machine.id == *id);
                found.map(|machine| match machine.number() {
                    Some(number) => Root::Machine(number),
                    None => Root::ThisMachine,
                })
            }
            Identity::Repository { id } => {
                let found = resolver::Repositories::repository(self, id).await?;
                found.map(|repository| Root::Repository(repository.number))
            }
            Identity::Alert { seq } => {
                let state = self.store.state();
                (alerts::every(&state).into_iter())
                    .find(|kept| kept.seq == *seq)
                    .map(|kept| Root::Alert(kept.id.unsigned_abs()))
            }
            Identity::Item { .. }
            | Identity::Thread { .. }
            | Identity::Approval { .. }
            | Identity::ThreadPost { .. }
            | Identity::ItemPost { .. }
            | Identity::Review { .. }
            | Identity::PrReview { .. } => anyhow::bail!("no path starts from {root}"),
        })
    }

    /// The number of the space `id`, here or on another machine; none once
    /// it is gone, and an error while the hub cannot say.
    pub(super) async fn numbered_space(
        &self,
        id: &SpaceId,
    ) -> Result<Option<shoal_ids::space_ids::SpaceNumber>> {
        let here = shoal_store::spaces::named(&self.store.state(), id);
        if let Some(here) = here {
            return here.number.context("the space has no number yet").map(Some);
        }
        if let Some(away) = self.hub.spaces_away(self).await? {
            if let Some(listed) = away.listed.iter().find(|listed| listed.space.id == *id) {
                return Ok(Some(listed.space.number));
            }
            // Another machine takes it over and has yet to report it.
            ensure!(
                !away.claimed.iter().any(|claimed| claimed.space == *id),
                "the space is on its way to another machine"
            );
        }
        ensure!(
            shoal_spaces::removed_operations::settled(&self.store.state(), id),
            "the space is being removed or moved"
        );
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
