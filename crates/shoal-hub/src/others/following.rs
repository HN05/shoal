use std::{convert::Infallible, sync::Arc, time::Duration};

use anyhow::Result;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::link::Call,
    subscriptions::{catch_up::RecordNews, changes::Changes, replica::Replica},
};
use shoal_replica::session::{Outcome, Session};
use tokio::time::Instant;

use super::{
    offered::OtherRecords,
    peers::{LinkPeer, Peer},
    storing::Writes,
};
use crate::{Hub, log, session::Calls, time::UnixTime};

/// How often a member looks whether the stored times trail too far.
const MARK_EVERY: Duration = Duration::from_secs(60);

/// Where the records are kept beside memory.
pub(super) enum Keeping {
    /// In this machine's store, while it is this member of its network.
    Stored(MemberId),
    /// In the rows of the hub, which this machine is.
    Rows,
}

/// How far this machine follows the hub: the session, and the records it
/// applied.
#[derive(Debug, Clone, Default)]
pub(super) struct Following {
    session: Session,
    replica: Replica,
    /// Whether the hub listed its machines since this machine started.
    listed: bool,
    /// Whether readers were offered these records.
    offered: bool,
}

impl Following {
    pub(super) fn new(session: Session, replica: Replica) -> Self {
        Self {
            session,
            replica,
            listed: false,
            offered: false,
        }
    }

    fn take(&mut self, news: RecordNews) -> Outcome {
        match news {
            RecordNews::Listing(listing) => {
                self.listed = true;
                let listing = (listing.into_iter())
                    .map(|(machine, reach)| (Some(machine), reach))
                    .collect();
                self.session.listed(listing, &mut self.replica)
            }
            RecordNews::Delivery(delivery) => self.session.delivered(delivery, &mut self.replica),
        }
    }

    fn records(&self) -> OtherRecords {
        OtherRecords::new(self.replica.clone(), &self.session)
    }

    /// Whether the records of every machine the hub listed arrived.
    fn complete(&self) -> bool {
        self.listed && (self.session.machines()).all(|(_, freshness)| freshness.is_some())
    }
}

impl Hub {
    pub(super) async fn follow_link(
        &self,
        calls: &Arc<Calls>,
        following: &mut Following,
        keeping: &Keeping,
    ) -> Result<Infallible> {
        let mut peer = LinkPeer::new(calls.duplex(Call::FollowRecords).await?);
        self.follow_until_lost(&mut peer, following, keeping).await
    }

    /// Follow `peer`, and once that fails, count its records as current when
    /// this machine last heard from it.
    pub(super) async fn follow_until_lost(
        &self,
        peer: &mut impl Peer,
        following: &mut Following,
        keeping: &Keeping,
    ) -> Result<Infallible> {
        let followed = self.follow(peer, following, keeping).await;
        self.stopped_following(following, keeping, peer.heard())
            .await;
        followed
    }

    /// Take what `peer` sends into the records, and ask it for what the
    /// session wants, until either fails.
    pub(super) async fn follow(
        &self,
        peer: &mut impl Peer,
        following: &mut Following,
        keeping: &Keeping,
    ) -> Result<Infallible> {
        for catch_up in following.session.opened() {
            peer.ask(catch_up).await?;
        }
        let mut marks = tokio::time::interval_at(Instant::now() + MARK_EVERY, MARK_EVERY);
        marks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                news = peer.news() => {
                    let mut next = following.clone();
                    let Outcome { changes, catch_up } = next.take(news?);
                    self.keep(&next, keeping, &changes, peer.heard()).await?;
                    *following = next;
                    self.offer(following, &changes);
                    for catch_up in catch_up {
                        peer.ask(catch_up).await?;
                    }
                }
                _ = marks.tick() => self.keep(following, keeping, &[], peer.heard()).await?,
            }
        }
    }

    /// Count every record stale since this machine last heard from the hub.
    pub(super) async fn stopped_following(
        &self,
        following: &mut Following,
        keeping: &Keeping,
        heard: UnixTime,
    ) {
        following.session.lost(heard);
        if let Err(error) = self.keep(following, keeping, &[], heard).await {
            log!(
                "hub: could not record until when the other machines' records were current: {error:#}"
            );
        }
        self.offer(following, &[]);
    }

    /// Store what a step left of `following` before anyone reads it.
    async fn keep(
        &self,
        following: &Following,
        keeping: &Keeping,
        changes: &[Changes],
        now: UnixTime,
    ) -> Result<()> {
        let Keeping::Stored(member) = keeping else {
            return Ok(());
        };
        let writes = Writes::of(&self.store.state(), &following.session, changes, now)?;
        self.store_others(member, writes).await
    }

    /// Offer readers what the store kept, all there is until the hub is
    /// reached.
    pub(super) fn offer_stored(&self, following: &mut Following) {
        following.offered = true;
        self.others.offer_whole(following.records());
    }

    /// Offer readers the records, first as a whole once they are complete,
    /// so a hub that starts never shows a part of its rows.
    fn offer(&self, following: &mut Following, changes: &[Changes]) {
        let records = following.records();
        if following.offered {
            self.others.offer(records, changes);
        } else if following.complete() {
            following.offered = true;
            self.others.offer_whole(records);
        }
    }
}
