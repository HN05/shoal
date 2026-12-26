//! The hub's replica of every machine's protocol records: a row per source
//! machine and record key, numbered in a log of the hub's store. See
//! `docs/design/hub.md#the-hubs-replica`.
use std::{convert::Infallible, time::Duration};

use anyhow::{Result, anyhow, ensure};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{change_log::Sequence, subscriptions::catch_up::Delivery};
use shoal_store::{State, Write};

use crate::{Hub, daemon::Daemon, kept_messages, log, members, reports::RETRY, time::UnixTime};
use applying::{Held, Taken};
pub(crate) use following::Follower;
use pushers::Pushing;
use pushing::Destination;
use rows::StoredSource;

mod answering;
pub(crate) mod applying;
pub(crate) mod deliveries;
mod expiry;
mod following;
pub(crate) mod outlines;
pub(crate) mod pushers;
mod pushing;
pub(crate) mod rows;
pub(crate) mod view_batches;

/// How often the hub forgets the removal markers older than a day.
const EXPIRY_PASS: Duration = Duration::from_secs(60 * 60);

impl Hub {
    /// While this machine is the hub, keep its own records in the replica
    /// and forget old removal markers.
    pub(crate) async fn keep_replica(&self, daemon: &dyn Daemon) {
        let mut reloaded = self.config.watch();
        loop {
            if self.is_hub(daemon) {
                tokio::select! {
                    never = self.keep_own_rows(daemon) => match never {},
                    never = self.keep_expiring_removals() => match never {},
                    () = self.hub_role_ended(daemon) => {}
                }
            } else if reloaded.changed().await.is_err() {
                return std::future::pending().await;
            }
            reloaded.borrow_and_update();
        }
    }

    /// Take `delivery` of a machine's records into the rows.
    pub(crate) async fn take_delivery(&self, delivery: Delivery) -> Result<Taken> {
        let now = UnixTime::now();
        let taken = (self.store)
            .write(move |tx| take_delivery(tx, delivery, now))
            .await?;
        // Even without a changed row, it may have made the machine readable.
        if matches!(taken, Taken::Applied { .. }) {
            self.replica_changed();
        }
        Ok(taken)
    }

    /// Wake the followers of the replica, whose rows or machines changed.
    pub(crate) fn replica_changed(&self) {
        self.replica_changes.send_replace(());
    }

    async fn keep_own_rows(&self, daemon: &dyn Daemon) -> Infallible {
        loop {
            let Err(error) = self.copy_own_records(daemon).await;
            log!("hub: could not copy this machine's records into the replica: {error:#}");
            tokio::time::sleep(RETRY).await;
        }
    }

    /// Copy this machine's state records into the replica as any member
    /// pushes its own.
    async fn copy_own_records(&self, daemon: &dyn Daemon) -> Result<Infallible> {
        let own = self.own_member().await?;
        let held = rows::source(&self.store.state(), &own).and_then(|source| source.pushed());
        let mut rows = OwnRows(self.pushing(own.clone()));
        let Err(error) = self.push_view(daemon, &own, held, &mut rows).await;
        rows.0.end().await;
        Err(error)
    }

    async fn keep_expiring_removals(&self) -> Infallible {
        loop {
            let now = UnixTime::now();
            let expired = self.store.write(move |tx| expire_removals(tx, now));
            if let Err(error) = self.slow_record.pass("hub replica expiry", expired).await {
                log!("hub: could not forget the replica's old removals: {error:#}");
            }
            tokio::time::sleep(EXPIRY_PASS).await;
        }
    }
}

/// The hub's rows of its own machine.
struct OwnRows<'hub>(Pushing<'hub>);

impl Destination for OwnRows<'_> {
    async fn take(&mut self, delivery: Delivery) -> Result<()> {
        self.0.take(delivery).await
    }
}

/// Take `delivery` into the rows of its machine, numbering the rows it
/// changes with the hub's next sequence number, and redraw their outlines.
fn take_delivery(tx: &Write<'_>, delivery: Delivery, now: UnixTime) -> Result<Taken> {
    let machine = (delivery.cursor().machine.clone())
        .ok_or_else(|| anyhow!("a delivery of records names no machine"))?;
    let state = tx.state();
    ensure!(
        members::admitted(&state, &machine),
        "{machine} is not a member of the network"
    );
    let held = held_rows(&state, &machine, &delivery);
    let source = rows::source(&state, &machine);
    let pushed = source.as_ref().and_then(StoredSource::pushed);
    let (log, through) = rows::log_or_new(tx)?;
    let sequence = Sequence::new(through.get() + 1);
    let taken = applying::take(&held, pushed.as_ref(), delivery, sequence, now)?;
    let Taken::Applied {
        rows: changed,
        pushed,
    } = &taken
    else {
        if taken.continues() {
            rows::mark_current(tx, &machine, now);
        }
        return Ok(taken);
    };
    if !changed.is_empty() {
        rows::put_log(tx, &log, sequence);
    }
    for row in changed {
        rows::put_row(tx, row.clone());
    }
    let expired_through = source.map_or(Sequence::START, |source| source.expired_through);
    rows::put_source(
        tx,
        StoredSource {
            machine: machine.clone(),
            pushed: Some(kept_messages::keep(pushed)?),
            expired_through,
            current_at: Some(now),
        },
    );
    outlines::redraw(tx, &machine, changed);
    Ok(taken)
}

/// The rows `delivery` may change: for a snapshot, which removes the
/// records it lacks, every row of its machine, and for a batch only the
/// rows of the records it changes.
fn held_rows<'a>(state: &'a State, machine: &MemberId, delivery: &Delivery) -> Held<'a> {
    match delivery {
        Delivery::Snapshot { .. } => (rows::of(state, machine))
            .map(|row| ((row.kind.clone(), row.id.clone()), row))
            .collect(),
        Delivery::Batch { changes, .. } => (changes.iter())
            .filter_map(|change| {
                let key = change.key();
                let kind = key.kind.as_str().to_owned();
                let row = rows::row(state, machine, &kind, &key.id)?;
                Some(((kind, key.id), row))
            })
            .collect(),
    }
}

/// Forget the removal markers older than a day, and the number through
/// which each machine's rows forgot them.
fn expire_removals(tx: &Write<'_>, now: UnixTime) -> Result<()> {
    let state = tx.state();
    let expired = expiry::expired(state.all::<rows::ReplicaRowKind>(), now);
    for row in &expired.rows {
        rows::remove_row(tx, row);
    }
    for (machine, through) in expired.through {
        let source = rows::source(&state, &machine).unwrap_or_else(|| StoredSource {
            machine: machine.clone(),
            pushed: None,
            expired_through: Sequence::START,
            current_at: None,
        });
        let expired_through = source.expired_through.max(through);
        rows::put_source(
            tx,
            StoredSource {
                expired_through,
                ..source
            },
        );
    }
    Ok(())
}

/// Forget the rows and outlines of `machine`, which left the network.
pub(crate) fn forget(tx: &Write<'_>, machine: &MemberId) {
    let state = tx.state();
    for row in rows::of(&state, machine) {
        rows::remove_row(tx, row);
    }
    rows::remove_source(tx, machine);
}

#[cfg(test)]
pub(crate) mod tests;
