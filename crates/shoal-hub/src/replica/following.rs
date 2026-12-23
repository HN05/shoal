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
            let served = hub.follow_records(&follower, &mut out, incoming).await;
            out.end(served.err().map(|error| format!("{error:#}")))
                .await;
        });
    }

    async fn follow_records(
        &self,
        follower: &MemberId,
        out: &mut Outgoing,
        incoming: Option<Incoming>,
    ) -> Result<()> {
        let incoming = incoming.context("a follow of records comes on a duplex stream")?;
        let mut catch_ups = Messages::new(incoming);
        let mut changed = self.replica_changes.subscribe();
        self.store
            .write(|tx| rows::log_or_new(tx).map(drop))
            .await?;
        let mut follow = Follow::default();
        let mut forward_at = None;
        loop {
            if let Some(listing) = follow.listed(self.records_listing(follower).await?) {
                // So no listing runs ahead of the rows: a machine listed
                // online again is current with what it brought back.
                forward_at = None;
                self.forward_records(&mut follow, out).await?;
                write_message(out, &RecordNews::Listing(listing)).await?;
            }
            tokio::select! {
                catch_up = catch_ups.next::<CatchUp>() => {
                    let Some(catch_up) = catch_up? else {
                        return Ok(());
                    };
                    if let Some(delivery) = follow.answer(&self.store.state(), &catch_up)? {
                        write_message(out, &RecordNews::Delivery(delivery)).await?;
                    }
                }
                Ok(()) = changed.changed() => {
                    changed.borrow_and_update();
                    forward_at.get_or_insert_with(|| Instant::now() + FORWARD_WINDOW);
                }
                () = sleep_until(forward_at.unwrap_or_else(Instant::now)), if forward_at.is_some() => {
                    forward_at = None;
                    self.forward_records(&mut follow, out).await?;
                }
            }
        }
    }

    async fn forward_records(&self, follow: &mut Follow, out: &mut Outgoing) -> Result<()> {
        for delivery in follow.forward(&self.store.state())? {
            write_message(out, &RecordNews::Delivery(delivery)).await?;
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
