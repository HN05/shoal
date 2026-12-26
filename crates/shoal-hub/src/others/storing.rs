use std::{collections::BTreeSet, time::Duration};

use anyhow::{Result, ensure};
use shoal_core::fsutil::off_runtime;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::subscriptions::{
    changes::{Change, Changes, Member},
    records::RecordKey,
    replica::{Every, Replica},
};
use shoal_replica::session::{Freshness, Held, Session};
use shoal_store::{State, Write};

use super::{
    following::Following,
    records::{self, StoredRecord, StoredSource},
};
use crate::{Hub, kept_messages, log, membership, time::UnixTime};

/// How far the stored time of a machine's records may trail while they are
/// current, so an idle network writes once in this time.
const TRAILS: Duration = Duration::from_secs(5 * 60);

/// What a step changes in the store: the records it changed with how far
/// they then hold each machine, which one transaction writes.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Writes {
    put: Vec<StoredRecord>,
    removed: Vec<(MemberId, RecordKey)>,
    sources: Vec<StoredSource>,
    /// The machines the hub no longer lists, whose records go with them.
    dropped: Vec<MemberId>,
}

impl Writes {
    /// What brings the store at `state` to what `session` holds at `now`,
    /// once a step made `changes` of the records.
    pub(super) fn of(
        state: &State,
        session: &Session,
        changes: &[Changes],
        now: UnixTime,
    ) -> Result<Self> {
        let mut writes = Self::default();
        let mut held = BTreeSet::new();
        for source in session.held(now) {
            let Some(machine) = source.cursor.machine.clone() else {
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
        cursor: kept_messages::keep(&held.cursor)?,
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

/// What the store at `state` holds of each machine, and the machines whose
/// records or cursor another release wrote, which start over.
fn restore(state: &State) -> (Vec<Held>, Replica, Vec<MemberId>) {
    let (mut held, mut replica, mut unread) = (Vec::new(), Replica::default(), Vec::new());
    for source in records::sources(state) {
        let machine = &source.machine;
        match read(state, source) {
            Ok((source, members)) => {
                let sequence = source.cursor.sequence;
                let _ = replica.replace(Some(machine), sequence, members, &Every);
                held.push(source);
            }
            Err(error) => {
                log!("hub: starting over with the records of {machine}: {error:#}");
                unread.push(machine.clone());
            }
        }
    }
    (held, replica, unread)
}

fn read(state: &State, source: &StoredSource) -> Result<(Held, Vec<Member>)> {
    let members = records::of(state, &source.machine)
        .map(|record| kept_messages::take(&record.member))
        .collect::<Result<_>>()?;
    let held = Held {
        cursor: kept_messages::take(&source.cursor)?,
        last_current: source.last_current,
    };
    Ok((held, members))
}

impl Hub {
    /// Where following the hub goes on from: the stored records, once every
    /// write that a cancelled step left on the store's queue landed.
    pub(super) async fn stored_following(&self) -> Result<Following> {
        self.store.write(|_| Ok(())).await?;
        let state = self.store.state();
        let (held, replica, unread) = off_runtime::run(move || Ok(restore(&state))).await?;
        if !unread.is_empty() {
            let forgotten = self.store.write(move |tx| {
                for machine in &unread {
                    records::remove_source(tx, machine);
                }
                Ok(())
            });
            forgotten.await?;
        }
        Ok(Following::new(Session::restored(held), replica))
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
