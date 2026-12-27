//! One look at everything a space watches: read it, record what changed and
//! tell the space.
use std::collections::HashMap;

use anyhow::{Result, anyhow};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::following::Pace;
use shoal_protocol::time::UnixTime;
use shoal_selectors::Selector;
use shoal_store::Write;

use crate::Watches;
use crate::daemon::{Daemon, Place, Reads, Records, Wanted};
use crate::deliver::{self, NewChange};
use crate::follow::{Followed, Read, follow, placed};
use crate::identity::Identity;
use crate::observe::Access;
use crate::records::{self, StoredWatch};

/// What a space watches before a look at it.
struct Before {
    watches: Vec<StoredWatch>,
    /// The entities whose changes it has yet to hear of.
    untold: Vec<Identity>,
}

/// A watch as the look found it recorded, with the path it was read by.
struct Looked {
    recorded: StoredWatch,
    placed: StoredWatch,
    read: Read,
}

/// What a look read, which [`Watches::record`] records.
pub(crate) struct Look {
    owner: SpaceId,
    at: UnixTime,
    watches: Vec<Looked>,
    access: AccessTo,
}

/// Whether the space reads each entity a look came across.
#[derive(Default)]
struct AccessTo(HashMap<String, Access>);

impl Watches {
    /// Look at what the space `owner` watches once. The pace at which to
    /// go on; none while it is done, or has nothing to hear of.
    pub(crate) async fn look(&self, daemon: &dyn Daemon, owner: &SpaceId) -> Result<Option<Pace>> {
        let Some((look, pace)) = self.read(daemon, owner).await else {
            return Ok(None);
        };
        if self.record(look).await? {
            daemon.agents().announce(owner);
        }
        Ok(Some(pace))
    }

    /// Whether an alert was queued.
    pub(crate) async fn record(&self, look: Look) -> Result<bool> {
        let records = self.records.clone();
        (self.store)
            .write(move |tx| record(tx, &*records, look))
            .await
    }

    fn before(&self, owner: &SpaceId) -> Option<Before> {
        let state = self.store.state();
        if self.records.is_done(&state, owner) {
            return None;
        }
        let watches: Vec<StoredWatch> = (records::watches_of(&state, owner).into_iter())
            .cloned()
            .collect();
        let mut untold: Vec<Identity> = Vec::new();
        for change in records::changes_of(&state, owner) {
            if !untold.contains(&change.heard.identity) {
                untold.push(change.heard.identity.clone());
            }
        }
        (!watches.is_empty() || !untold.is_empty()).then_some(Before { watches, untold })
    }

    pub(crate) async fn read(&self, daemon: &dyn Daemon, owner: &SpaceId) -> Option<(Look, Pace)> {
        let Before {
            watches,
            mut untold,
        } = self.before(owner)?;
        let mut found = Vec::new();
        for watch in watches {
            let place = match &watch.root {
                Some(root) => Some(daemon.roots().place(root).await),
                None => None,
            };
            let placed = placed(watch.clone(), place);
            let known = match (&watch.root, place) {
                (Some(root), Some(Place::Gone)) => Some(Read::Gone(root.clone())),
                // Another entity may have its number by now.
                (Some(_), Some(Place::Unknown)) => Some(Read::Read(Err(unplaced(&watch)))),
                _ => None,
            };
            found.push((placed, watch, known));
        }
        let wanted = {
            let state = self.store.state();
            (found.iter())
                .filter(|(.., known)| known.is_none())
                .map(|(placed, ..)| Wanted {
                    path: placed.path.clone(),
                    members: records::members_of(&state, &placed.id),
                })
                .collect()
        };
        untold.extend(found.iter().filter_map(|(.., known)| match known {
            Some(Read::Gone(root)) => Some(root.clone()),
            _ => None,
        }));
        let at = UnixTime::now();
        let reads = daemon.entities().read(owner, wanted, untold);
        let Reads {
            watches,
            access,
            pace,
        } = reads.await;
        let access = AccessTo::of(access);
        let mut reads = watches.into_iter();
        let mut watches = Vec::new();
        for (placed, recorded, known) in found {
            let Some(read) = known.or_else(|| reads.next().map(Read::Read)) else {
                continue;
            };
            watches.push(Looked {
                recorded,
                placed,
                read,
            });
        }
        let look = Look {
            owner: owner.clone(),
            at,
            watches,
            access,
        };
        Some((look, pace))
    }
}

fn unplaced(watch: &StoredWatch) -> anyhow::Error {
    let last = watch.path.root().map(Selector::from);
    let last = last.map_or_else(|| watch.path.to_string(), |last| last.to_string());
    anyhow!("nothing tells which number {last} has now")
}

/// Record what `look` changed and tell the space of it, unless the space
/// was done meanwhile or changed what it watches: another look reads what is
/// recorded now. Whether an alert was queued.
fn record(tx: &Write<'_>, others: &dyn Records, look: Look) -> Result<bool> {
    let Look {
        owner,
        at,
        watches,
        access,
    } = look;
    let current = |looked: &Looked| {
        records::watch(&tx.state(), &looked.recorded.id) == Some(&looked.recorded)
    };
    if others.is_done(&tx.state(), &owner) || !watches.iter().all(current) {
        return Ok(false);
    }
    let mut changes = Vec::new();
    for looked in watches {
        let held = records::members_of(&tx.state(), &looked.placed.id);
        let followed = follow(&looked.placed, held, looked.read, at);
        if looked.recorded.suspended.is_some() && !followed.suspended() {
            deliver::catch_up(tx, &owner);
        }
        changes.extend(apply(tx, &looked.placed, followed));
    }
    deliver::append(tx, &owner, changes);
    deliver::deliver(tx, others, &owner, |identity| access.to(identity))
}

/// The changes to tell of.
fn apply(tx: &Write<'_>, watch: &StoredWatch, followed: Followed) -> Vec<NewChange> {
    let (ended, changes) = match followed {
        Followed::Goes {
            watch,
            members,
            changes,
        } => {
            if let Some(members) = members {
                records::replace_members(tx, &watch.id, members);
            }
            records::put_watch(tx, *watch);
            (false, changes)
        }
        Followed::Ends { changes } => {
            records::end_watch(tx, watch);
            (true, changes)
        }
    };
    (changes.into_iter())
        .map(|heard| NewChange {
            watch: (!ended).then(|| watch.id.clone()),
            path: watch.path.clone(),
            heard,
        })
        .collect()
}

impl AccessTo {
    fn of(known: Vec<(Identity, Access)>) -> Self {
        Self(
            (known.into_iter())
                .map(|(identity, access)| (identity.to_string(), access))
                .collect(),
        )
    }

    fn to(&self, identity: &Identity) -> Access {
        (self.0.get(&identity.to_string()).copied()).unwrap_or(Access::Unknown)
    }
}

#[cfg(test)]
mod tests;
