use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use anyhow::{Result, ensure};
use shoal_core::fsutil::off_runtime;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::subscriptions::{
    changes::{Change, Changes, Member},
    cursors::Cursor,
    records::RecordKey,
    replica::{Every, Replica},
};
use shoal_replica::session::{Freshness, Held, Session};
use shoal_store::{State, Write};

use super::{
    following::Following,
    outlines::{self, Redrawn},
    records::{self, StoredRecord, StoredSource},
};
use crate::{Hub, kept_messages, log, membership, space_outlines::SpaceOutline, time::UnixTime};

/// How far the stored time of a machine's records may trail while they are
/// current, so an idle network writes once in this time.
const TRAILS: Duration = Duration::from_secs(5 * 60);

/// What a step changes in the store: the records it changed with their
/// outlines and how far they then hold each machine, which one transaction
/// writes.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Writes {
    put: Vec<StoredRecord>,
    removed: Vec<(MemberId, RecordKey)>,
    outlines: Redrawn,
    sources: Vec<StoredSource>,
    /// The machines the hub no longer lists, whose records go with them.
    dropped: Vec<MemberId>,
}

impl Writes {
    /// What brings the store at `state` to what `session` and `replica` hold
    /// at `now`, once a step made `changes` of the records.
    pub(super) fn of(
        state: &State,
        (session, replica): (&Session, &Replica),
        changes: &[Changes],
        now: UnixTime,
    ) -> Result<Self> {
        let mut writes = Self::default();
        let mut held = BTreeSet::new();
        for source in session.held(now) {
            let Some(machine) = source.machine.clone() else {
                continue;
            };
            let current = session.freshness(Some(&machine)) == Some(Freshness::Current);
            let stored = records::source(state, &machine);
            writes
                .sources
                .extend(due(stored, &machine, &source, current)?);
            held.insert(machine);
        }
        writes.dropped = (records::sources(state))
            .filter(|source| !held.contains(&source.machine))
            .map(|source| source.machine.clone())
            .collect();
        for batch in changes {
            let Some(machine) = (batch.machine.as_ref()).filter(|machine| held.contains(*machine))
            else {
                continue;
            };
            writes.outlines.redraw(state, machine, replica);
            for change in &batch.changes {
                match change {
                    Change::Put(member) => {
                        let kept = kept_messages::keep(member)?;
                        (writes.put).push(StoredRecord::kept(machine, change.key(), kept));
                    }
                    Change::Remove(key) => writes.removed.push((machine.clone(), key.clone())),
                }
            }
        }
        Ok(writes)
    }

    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn write(self, tx: &Write<'_>) {
        for machine in &self.dropped {
            records::remove_source(tx, machine);
        }
        for source in self.sources {
            records::put_source(tx, source);
        }
        for (machine, key) in &self.removed {
            records::remove_record(tx, machine, key);
        }
        for record in self.put {
            records::put_record(tx, record);
        }
        self.outlines.write(tx);
    }
}

/// The source to store for `held`, unless the `stored` one says as much.
/// While the records are current, only the time moves, and the stored one
/// may trail.
fn due(
    stored: Option<&StoredSource>,
    machine: &MemberId,
    held: &Held,
    current: bool,
) -> Result<Option<StoredSource>> {
    let source = StoredSource {
        machine: machine.clone(),
        cursor: held.cursor.as_ref().map(kept_messages::keep).transpose()?,
        last_current: held.last_current,
    };
    let says = stored.is_some_and(|stored| {
        stored.cursor == source.cursor
            && match current {
                true => held.last_current.duration_since(stored.last_current) < TRAILS,
                false => stored.last_current == held.last_current,
            }
    });
    Ok((!says).then_some(source))
}

/// Forget every machine's records, as this machine leaves its network or
/// joins another.
pub(crate) fn forget(tx: &Write<'_>) {
    let state = tx.state();
    for source in records::sources(&state) {
        records::remove_source(tx, &source.machine);
    }
}

/// What the store holds of each machine.
#[derive(Debug, Default)]
struct Restored {
    held: Vec<Held>,
    replica: Replica,
    /// The outlines of each machine whose records it does not hold.
    outlines: BTreeMap<MemberId, Vec<SpaceOutline>>,
    /// The machines whose records or cursor another release wrote.
    unread: Vec<MemberId>,
}

impl Restored {
    fn of(state: &State) -> Self {
        let mut restored = Self::default();
        for source in records::sources(state) {
            restored.source(state, source);
        }
        restored
    }

    fn source(&mut self, state: &State, source: &StoredSource) {
        let machine = &source.machine;
        let cursor = match read(state, source) {
            Ok(Some((cursor, members))) => {
                let _ = (self.replica).replace(Some(machine), cursor.sequence, members, &Every);
                Some(cursor)
            }
            Ok(None) => None,
            Err(error) => {
                log!("hub: going by the outlines of {machine}'s spaces: {error:#}");
                self.unread.push(machine.clone());
                None
            }
        };
        if cursor.is_none() {
            let outlines = outlines::of(state, machine).map(|stored| stored.space.clone());
            (self.outlines).insert(machine.clone(), outlines.collect());
        }
        self.held.push(Held {
            machine: Some(machine.clone()),
            cursor,
            last_current: source.last_current,
        });
    }
}

/// The stored records of `source`, or none where the store keeps only its
/// outlines.
fn read(state: &State, source: &StoredSource) -> Result<Option<(Cursor, Vec<Member>)>> {
    let Some(cursor) = &source.cursor else {
        return Ok(None);
    };
    let members = records::of(state, &source.machine)
        .map(|record| kept_messages::take(&record.member))
        .collect::<Result<_>>()?;
    Ok(Some((kept_messages::take(cursor)?, members)))
}

/// Forget the records of `machine`, which this release cannot read, but not
/// its outlines and since when they are stale.
fn forget_records(tx: &Write<'_>, machine: &MemberId) {
    records::remove_records(tx, machine);
    if let Some(source) = records::source(&tx.state(), machine) {
        records::put_source(
            tx,
            StoredSource {
                cursor: None,
                ..source.clone()
            },
        );
    }
}

impl Hub {
    /// Where following the hub goes on from: the stored records, or the
    /// outlines of those another release wrote, once every write that a
    /// cancelled step left on the store's queue landed.
    pub(super) async fn stored_following(&self) -> Result<Following> {
        self.store.write(|_| Ok(())).await?;
        let state = self.store.state();
        let restored = off_runtime::run(move || Ok(Restored::of(&state))).await?;
        let Restored {
            held,
            replica,
            outlines,
            unread,
        } = restored;
        if !unread.is_empty() {
            let forgotten = self.store.write(move |tx| {
                for machine in &unread {
                    forget_records(tx, machine);
                }
                Ok(())
            });
            forgotten.await?;
        }
        Ok(Following::new(Session::restored(held), replica, outlines))
    }

    /// Store a step's `writes` while this machine is `member` of its
    /// network.
    pub(super) async fn store_others(&self, member: &MemberId, writes: Writes) -> Result<()> {
        if writes.is_empty() {
            return Ok(());
        }
        let member = member.clone();
        let stored = self.store.write(move |tx| {
            let joined = membership::load(&tx.state());
            ensure!(
                joined.is_some_and(|joined| !joined.revoked && joined.membership.member == member),
                "this machine is no longer {member} in the network"
            );
            writes.write(tx);
            Ok(())
        });
        (self.slow_record)
            .pass("hub other machines' records", stored)
            .await
    }
}

#[cfg(test)]
mod tests;
