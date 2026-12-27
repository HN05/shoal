//! The watches of a space that is removed, until it is restored here or a
//! package takes it to another machine.
use std::collections::HashMap;

use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::repository::OriginKey;
use shoal_protocol::time::UnixTime;
use shoal_protocol::transfer::PackedWatches;
use shoal_store::removed_spaces::RemovedSpaceKind;
use shoal_store::repositories;
use shoal_store::{
    Key, State, Write,
    kinds::{OnRemove, Reference},
};

use crate::Watches;
use crate::deliver;
use crate::follow::ended;
use crate::identity::Identity;
use crate::records::{self, Member, StoredChange, StoredDelivery, StoredWatch};

shoal_store::stored_record! {
    pub(crate) KeptKind(KeptWatches) kind kept_watches {
        const REFERENCES: &'static [Reference<KeptWatches>] = &[Reference::kind::<RemovedSpaceKind>(
            "removed",
            |kept| (!kept.reopened).then(|| Key::new(kept.space.as_str())),
            OnRemove::Cascade,
        )];

        fn key(kept: &KeptWatches) -> Key {
            Key::new(kept.space.as_str())
        }

        fn space(kept: &KeptWatches) -> Option<SpaceId> {
            Some(kept.space.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = KeptWriter;
    samples = tests::kept();
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct KeptWatches {
    space: SpaceId,
    /// Whether a restore took the removal record and has yet to give the
    /// space all it had, such as the links its watches read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reopened: bool,
    pub(crate) watches: Vec<KeptWatch>,
    /// What waits to be told, the oldest first.
    pub(crate) changes: Vec<StoredChange>,
    pub(crate) delivery: StoredDelivery,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct KeptWatch {
    pub(crate) watch: StoredWatch,
    pub(crate) members: Vec<Member>,
}

/// What a package takes along.
#[derive(Serialize, Deserialize)]
struct Packed {
    kept: KeptWatches,
    /// The origins of the repositories that paths start from, by which
    /// another machine finds its own.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    origins: HashMap<RepositoryId, OriginKey>,
}

/// Keep the watches of the space `id` with its removal record, which is
/// recorded already and takes them along when it goes.
pub fn keep(tx: &Write<'_>, id: &SpaceId, now: UnixTime) {
    deliver::suspend(tx, id, now);
    let state = tx.state();
    // A restore cut short leaves its watches here.
    let left = || kept_of(&state, id).filter(|kept| kept.reopened).cloned();
    match gathered(&state, id).or_else(left) {
        Some(kept) => put(tx, kept, false),
        None => {
            tx.remove(&KeptWriter::new(), &Key::new(id.as_str()));
        }
    }
}

/// Keep the watches of the space `id` beyond its removal record, which its
/// restore is about to take.
pub fn reopen(tx: &Write<'_>, id: &SpaceId) {
    if let Some(kept) = kept_of(&tx.state(), id).cloned() {
        put(tx, kept, true);
    }
}

impl Watches {
    /// Finish the restores that the daemon's end cut short.
    pub async fn finish_restores(&self) -> Result<()> {
        let finish = |tx: &Write<'_>| {
            finish_restores(tx);
            Ok(())
        };
        self.store.write(finish).await
    }
}

fn finish_restores(tx: &Write<'_>) {
    let state = tx.state();
    let reopened = state.all::<KeptKind>().filter(|kept| kept.reopened);
    for id in reopened.map(|kept| &kept.space) {
        match shoal_store::spaces::exists(&state, id) {
            true => restore(tx, id),
            false => {
                tx.remove(&KeptWriter::new(), &Key::new(id.as_str()));
            }
        }
    }
}

pub(crate) fn kept_of<'s>(state: &'s State, id: &SpaceId) -> Option<&'s KeptWatches> {
    state.get::<KeptKind>(&Key::new(id.as_str()))
}

fn put(tx: &Write<'_>, kept: KeptWatches, reopened: bool) {
    tx.put(&KeptWriter::new(), KeptWatches { reopened, ..kept });
}

/// Give the space `id`, which is restored, the watches kept of it.
pub fn restore(tx: &Write<'_>, id: &SpaceId) {
    let Some(kept) = kept_of(&tx.state(), id).cloned() else {
        return;
    };
    let KeptWatches {
        space: _,
        reopened: _,
        watches,
        changes,
        delivery,
    } = kept;
    for KeptWatch { watch, members } in watches {
        let id = watch.id.clone();
        records::put_watch(tx, watch);
        records::replace_members(tx, &id, members);
    }
    for change in changes {
        records::put_change(tx, change);
    }
    records::put_delivery(tx, delivery);
    tx.remove(&KeptWriter::new(), &Key::new(id.as_str()));
}

/// The watches of the space `id`, live or removed, for a package written at
/// `now`.
pub fn pack(state: &State, id: &SpaceId, now: UnixTime) -> Result<Option<PackedWatches>> {
    let kept = match gathered(state, id) {
        Some(live) => Some(live.suspended(now)),
        None => kept_of(state, id).cloned(),
    };
    let packed = kept.map(|kept| Packed {
        origins: kept.origins(state),
        kept,
    });
    (packed.map(|packed| serde_json::to_value(packed).map(PackedWatches)))
        .transpose()
        .context("pack the saved watches")
}

/// Keep the watches a package brought of the space `id` with its removal
/// record, for its restore.
pub fn unpack(tx: &Write<'_>, id: &SpaceId, packed: PackedWatches, now: UnixTime) -> Result<()> {
    let Packed { kept, origins } =
        serde_json::from_value(packed.0).context("read the saved watches of the package")?;
    let state = tx.state();
    let known = repositories::repositories(&state);
    let here = |id: &RepositoryId| {
        let origin = origins.get(id);
        (known.iter())
            .find(|known| {
                known.id == *id || (origin.is_some() && known.origin_key().as_ref() == origin)
            })
            .map(|known| known.id.clone())
    };
    let kept = KeptWatches {
        space: id.clone(),
        ..kept.arrived(here, now)
    };
    put(tx, kept, false);
    Ok(())
}

/// What the space `id` watches and how far it heard of that. It leaves out
/// what each watch last saw, which nearly every look moves on.
pub fn heard_so_far(state: &State, id: &SpaceId) -> serde_json::Value {
    let watches: Vec<_> = (records::watches_of(state, id).into_iter())
        .map(|watch| (watch.path.to_string(), &watch.on))
        .collect();
    serde_json::json!({
        "watches": watches,
        "next_change": records::delivery(state, id).next,
    })
}

/// The watches of the space `id` with all it has not read; none where it
/// has neither.
fn gathered(state: &State, id: &SpaceId) -> Option<KeptWatches> {
    let watches: Vec<KeptWatch> = (records::watches_of(state, id).into_iter())
        .map(|watch| KeptWatch {
            watch: watch.clone(),
            members: records::members_of(state, &watch.id),
        })
        .collect();
    let changes: Vec<StoredChange> = (deliver::unread(state, id).into_iter()).cloned().collect();
    (!watches.is_empty() || !changes.is_empty()).then(|| KeptWatches {
        space: id.clone(),
        reopened: false,
        watches,
        changes,
        delivery: StoredDelivery {
            alert: None,
            ..records::delivery(state, id)
        },
    })
}

impl KeptWatches {
    fn suspended(mut self, now: UnixTime) -> Self {
        self.delivery.catching_up = false;
        for kept in &mut self.watches {
            kept.watch.suspend(now);
        }
        self
    }

    fn origins(&self, state: &State) -> HashMap<RepositoryId, OriginKey> {
        (self.watches.iter())
            .filter_map(|kept| match &kept.watch.root {
                Some(Identity::Repository { id }) => {
                    let origin = repositories::repository(state, id)?.origin_key()?;
                    Some((id.clone(), origin))
                }
                _ => None,
            })
            .collect()
    }

    /// Without what only the machine it came from knows. No other knows its
    /// alerts, and `here` says which repository this one has for one of
    /// that machine, as each registers its own.
    fn arrived(
        mut self,
        here: impl Fn(&RepositoryId) -> Option<RepositoryId>,
        now: UnixTime,
    ) -> Self {
        let watches = std::mem::take(&mut self.watches);
        for mut kept in watches {
            let root = kept.watch.root.take();
            kept.watch.root = match &root {
                Some(Identity::Repository { id }) => here(id).map(|id| Identity::Repository { id }),
                Some(Identity::Alert { .. }) => None,
                root => root.clone(),
            };
            if let (Some(gone), None) = (root, &kept.watch.root) {
                self.end(&kept, gone, now);
                continue;
            }
            if (kept.members.iter()).any(|member| member.identity.is_of_one_machine()) {
                kept.watch.begun = false;
                kept.members.clear();
            }
            self.watches.push(kept);
        }
        self
    }

    fn end(&mut self, kept: &KeptWatch, root: Identity, now: UnixTime) {
        let KeptWatch { watch, members } = kept;
        for change in &mut self.changes {
            if change.watch.as_ref() == Some(&watch.id) {
                change.watch = None;
            }
        }
        for heard in ended(watch, members, root, now) {
            self.changes.push(StoredChange {
                owner: watch.owner.clone(),
                number: self.delivery.next,
                watch: None,
                path: watch.path.clone(),
                heard,
            });
            self.delivery.next += 1;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
