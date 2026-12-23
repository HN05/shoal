use std::{convert::Infallible, sync::Arc};

use anyhow::{Context as _, Result, bail, ensure};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::link::Call,
    subscriptions::{catch_up::Delivery, cursors::Cursor},
};
use tokio::sync::broadcast::error::RecvError;

use super::{
    deliveries, rows,
    view_batches::{Resume, ViewBatches},
};
use crate::{
    Hub,
    daemon::Daemon,
    log,
    messages::{Messages, write_message},
    reports::RETRY,
    session::Calls,
    streams::{Incoming, Outgoing},
};

/// Where a push of this machine's state records goes.
pub(super) trait Destination {
    fn take(&mut self, delivery: Delivery) -> impl Future<Output = Result<()>> + Send;
}

impl Destination for Outgoing {
    async fn take(&mut self, delivery: Delivery) -> Result<()> {
        write_message(self, &delivery).await
    }
}

impl Hub {
    /// Keep the latest batches of this machine's view, from which a copy of
    /// its records resumes.
    pub(crate) async fn keep_view_batches(&self, daemon: &dyn Daemon) {
        let mut batches = daemon.own_records().changes();
        self.view_batches.send_modify(ViewBatches::forget);
        loop {
            match batches.recv().await {
                Ok(batch) => self.view_batches.send_modify(|kept| kept.received(&batch)),
                Err(RecvError::Lagged(_)) => self.view_batches.send_modify(ViewBatches::forget),
                Err(RecvError::Closed) => return std::future::pending().await,
            }
        }
    }

    /// While linked to the hub as `machine`, push this machine's state
    /// records to the hub's replica.
    pub(crate) async fn keep_pushing_records(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        machine: &MemberId,
    ) -> Infallible {
        loop {
            if let Err(error) = self.push_records(daemon, calls, machine).await {
                log!("hub: could not push this machine's records to the hub: {error:#}");
            }
            tokio::time::sleep(RETRY).await;
        }
    }

    async fn push_records(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        machine: &MemberId,
    ) -> Result<()> {
        let streams = calls.duplex(Call::PushRecords).await?;
        self.push_on(daemon, machine, streams).await
    }

    /// Push this machine's state records as `machine` on `streams`, from
    /// the cursor the hub writes first, until the hub ends them.
    pub(super) async fn push_on(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        (incoming, mut out): (Incoming, Outgoing),
    ) -> Result<()> {
        let mut messages = Messages::new(incoming);
        let held: Option<Cursor> = (messages.next().await?)
            .context("the hub ended the stream of this machine's records before its cursor")?;
        tokio::select! {
            pushed = self.push_view(daemon, machine, held, &mut out) => match pushed? {},
            ended = messages.next::<()>() => {
                ended?;
                bail!("the hub ended the stream of this machine's records")
            }
        }
    }

    /// Bring `destination`, which holds this machine's state records, as
    /// `machine`, through `held`, up to date, then keep it so. Its first
    /// delivery comes at once, even when it holds every batch.
    pub(super) async fn push_view(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        held: Option<Cursor>,
        destination: &mut impl Destination,
    ) -> Result<Infallible> {
        let mut kept = self.view_batches.subscribe();
        let mut sent = held;
        let mut delivered = false;
        loop {
            let resume = {
                let batches = kept.borrow_and_update();
                match delivered {
                    true => batches.resume(sent.as_ref()),
                    false => batches.first(sent.as_ref()),
                }
            };
            match resume {
                Resume::Snapshot => {
                    let mut forgotten = 0;
                    (self.view_batches).send_modify(|kept| forgotten = kept.want_snapshot());
                    let snapshot = daemon.own_records().snapshot().await?;
                    let cursor = Cursor {
                        machine: Some(machine.clone()),
                        log: snapshot.log,
                        sequence: snapshot.sequence,
                    };
                    (self.view_batches).send_modify(|kept| kept.snapshot_taken(forgotten, &cursor));
                    destination
                        .take(deliveries::snapshot(cursor.clone(), snapshot.members))
                        .await?;
                    sent = Some(cursor);
                    delivered = true;
                }
                Resume::Batches(batches) => {
                    for batch in batches {
                        let cursor = batch.cursor().clone();
                        destination.take(batch).await?;
                        sent = Some(cursor);
                        delivered = true;
                    }
                    kept.changed().await?;
                }
            }
        }
    }

    /// Take the state records the member `machine` pushes on `streams`
    /// into the replica.
    pub(crate) fn take_pushed_records(
        self: &Arc<Self>,
        machine: MemberId,
        (mut out, incoming): (Outgoing, Option<Incoming>),
    ) {
        let hub = self.clone();
        tokio::spawn(async move {
            let mut pushing = hub.pushing(machine.clone());
            let taken = async {
                let incoming = incoming.context("a push of records comes on a duplex stream")?;
                let held = rows::source(&hub.store.state(), &machine);
                write_message(&mut out, &held.as_ref().and_then(|held| held.pushed())).await?;
                let mut messages = Messages::new(incoming);
                while let Some(delivery) = messages.next::<Delivery>().await? {
                    ensure!(
                        delivery.cursor().machine.as_ref() == Some(&machine),
                        "{machine} pushed another machine's records"
                    );
                    pushing.take(delivery).await?;
                }
                Ok(())
            };
            let taken: Result<()> = taken.await;
            pushing.end().await;
            out.end(taken.err().map(|error| format!("{error:#}"))).await;
        });
    }
}
