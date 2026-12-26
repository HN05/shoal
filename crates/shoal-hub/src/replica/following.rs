use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::subscriptions::catch_up::{CatchUp, Reach, RecordNews};
use tokio::time::{Instant, sleep_until};

use super::{answering, answering::Follow, rows};
use crate::{
    Hub,
    messages::{Messages, write_message},
    streams::{Incoming, Outgoing},
};

/// How long the hub gathers changes to the rows before it forwards them,
/// so a record that changes again meanwhile costs a follower one change.
const FORWARD_WINDOW: Duration = Duration::from_millis(500);

/// Whoever follows the hub's rows.
pub(crate) trait Follower: Send {
    /// The next catch-up it asks for, or none once it stopped following.
    /// Cancelling it loses nothing.
    fn catch_up(&mut self) -> impl Future<Output = Result<Option<CatchUp>>> + Send;

    fn send(&mut self, news: RecordNews) -> impl Future<Output = Result<()>> + Send;
}

/// A member that follows on a stream of its link.
struct Streamed<'out> {
    out: &'out mut Outgoing,
    catch_ups: Messages,
}

impl Follower for Streamed<'_> {
    async fn catch_up(&mut self) -> Result<Option<CatchUp>> {
        self.catch_ups.next().await
    }

    async fn send(&mut self, news: RecordNews) -> Result<()> {
        write_message(self.out, &news).await
    }
}

impl Hub {
    /// Serve the member `follower` the other machines' state records on
    /// `streams`.
    pub(crate) fn serve_records(
        self: &Arc<Self>,
        follower: MemberId,
        (mut out, incoming): (Outgoing, Option<Incoming>),
    ) {
        let hub = self.clone();
        tokio::spawn(async move {
            let served = async {
                let incoming = incoming.context("a follow of records comes on a duplex stream")?;
                let mut streamed = Streamed {
                    out: &mut out,
                    catch_ups: Messages::new(incoming),
                };
                hub.follow_records(&follower, &mut streamed).await
            };
            let served = served.await;
            out.end(served.err().map(|error| format!("{error:#}")))
                .await;
        });
    }

    /// Bring `follower` the other machines' records as `machine` until it
    /// stops following.
    pub(crate) async fn follow_records(
        &self,
        machine: &MemberId,
        follower: &mut impl Follower,
    ) -> Result<()> {
        let mut changed = self.replica_changes.subscribe();
        self.store
            .write(|tx| rows::log_or_new(tx).map(drop))
            .await?;
        let mut follow = Follow::default();
        let mut forward_at = None;
        loop {
            if let Some(listing) = follow.listed(self.records_listing(machine).await?) {
                // So no listing runs ahead of the rows: a machine listed
                // online again is current with what it brought back.
                forward_at = None;
                self.forward_records(&mut follow, follower).await?;
                follower.send(RecordNews::Listing(listing)).await?;
            }
            tokio::select! {
                catch_up = follower.catch_up() => {
                    let Some(catch_up) = catch_up? else {
                        return Ok(());
                    };
                    if let Some(delivery) = follow.answer(&self.store.state(), &catch_up)? {
                        follower.send(RecordNews::Delivery(delivery)).await?;
                    }
                }
                Ok(()) = changed.changed() => {
                    changed.borrow_and_update();
                    forward_at.get_or_insert_with(|| Instant::now() + FORWARD_WINDOW);
                }
                () = sleep_until(forward_at.unwrap_or_else(Instant::now)), if forward_at.is_some() => {
                    forward_at = None;
                    self.forward_records(&mut follow, follower).await?;
                }
            }
        }
    }

    async fn forward_records(
        &self,
        follow: &mut Follow,
        follower: &mut impl Follower,
    ) -> Result<()> {
        for delivery in follow.forward(&self.store.state())? {
            follower.send(RecordNews::Delivery(delivery)).await?;
        }
        Ok(())
    }

    async fn records_listing(&self, follower: &MemberId) -> Result<BTreeMap<MemberId, Reach>> {
        let own = self.hub_identity().await?.public.clone();
        let pushing = self.pushers.current();
        let state = self.store.state();
        Ok(answering::listing(&state, &own, &pushing, follower))
    }
}

#[cfg(test)]
mod tests;
