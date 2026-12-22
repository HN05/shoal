//! The hub's replica of every machine's protocol records: a row per source
//! machine and record key, numbered in a log of the hub's store. See
//! `docs/design/hub.md#the-hubs-replica`.
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{change_log::Sequence, subscriptions::cursors::Cursor};
use shoal_replica::session::Delivery;
use shoal_store::{State, Write};
use tokio::sync::broadcast::error::RecvError;

use crate::{Hub, daemon::Daemon, kept_messages, log, reports::RETRY, time::UnixTime};
use applying::{Held, Taken};
use rows::StoredSource;

mod applying;
mod deliveries;
mod expiry;
pub(crate) mod rows;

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
        self.store
            .write(move |tx| take_delivery(tx, delivery, now))
            .await
    }

    async fn keep_own_rows(&self, daemon: &dyn Daemon) -> std::convert::Infallible {
        loop {
            if let Err(error) = self.copy_own_records(daemon).await {
                log!("hub: could not copy this machine's records into the replica: {error:#}");
                tokio::time::sleep(RETRY).await;
            }
        }
    }

    /// Take a snapshot of this machine's state records, then each later
    /// batch that changes one, until the view's batches outrun the copy,
    /// which then starts over.
    async fn copy_own_records(&self, daemon: &dyn Daemon) -> Result<()> {
        let own = self.own_member().await?;
        let records = daemon.own_records();
        let mut batches = records.changes();
        let snapshot = records.snapshot().await?;
        let mut cursor = Cursor {
            machine: Some(own),
            log: snapshot.log,
            sequence: snapshot.sequence,
        };
        self.take_own(deliveries::snapshot(cursor.clone(), snapshot.members))
            .await?;
        loop {
            let batch = match batches.recv().await {
                Ok(batch) => batch,
                Err(RecvError::Lagged(_)) => return Ok(()),
                Err(RecvError::Closed) => return std::future::pending().await,
            };
            if batch.sequence <= cursor.sequence {
                continue;
            }
            let through = Cursor {
                sequence: batch.sequence,
                ..cursor.clone()
            };
            if let Some(delivery) =
                deliveries::batch(cursor.sequence, through.clone(), &batch.changes)
            {
                self.take_own(delivery).await?;
                cursor = through;
            }
        }
    }

    async fn take_own(&self, delivery: Delivery) -> Result<()> {
        match self.take_delivery(delivery).await? {
            Taken::Applied { .. } | Taken::Held => Ok(()),
            Taken::Refused => bail!("the replica holds another run of this machine's view"),
        }
    }

    async fn keep_expiring_removals(&self) -> std::convert::Infallible {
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

/// Take `delivery` into the rows of its machine, numbering the rows it
/// changes with the hub's next sequence number.
fn take_delivery(tx: &Write<'_>, delivery: Delivery, now: UnixTime) -> Result<Taken> {
    let machine = (delivery.cursor().machine.clone())
        .ok_or_else(|| anyhow!("a delivery of records names no machine"))?;
    let state = tx.state();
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
            machine,
            pushed: Some(kept_messages::keep(pushed)?),
            expired_through,
        },
    );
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

/// Forget the rows of `machine`, which left the network.
pub(crate) fn forget(tx: &Write<'_>, machine: &MemberId) {
    let state = tx.state();
    for row in rows::of(&state, machine) {
        rows::remove_row(tx, row);
    }
    rows::remove_source(tx, machine);
}

#[cfg(test)]
mod tests;
