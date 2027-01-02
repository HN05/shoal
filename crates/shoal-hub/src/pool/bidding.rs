//! This machine's own bids, from the room admission holds for each to the
//! hub's word on how it ended.
use std::{collections::HashSet, sync::Arc};

use anyhow::{Context as _, Result, anyhow};
use futures_util::{StreamExt as _, stream::FuturesUnordered};
use shoal_ids::{bid_ids::BidId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::hub::{
    link::{Call, Reply},
    pool::{BidOutcome, PooledTask},
};
use shoal_schedule::placement::pool::Bid;

use super::{
    bids::window::Joining,
    claims::{self, Claimed, Step, Work},
    decide::{self, AfterBid, Heard, LOOK_EVERY},
    holds::BidTask,
};
use crate::{Hub, daemon::Daemon, log};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenBid {
    pub space: SpaceId,
    pub repository: Option<RepositoryId>,
    pub work: Work,
    pub task: BidTask,
}

impl Hub {
    /// Hold room for the task of `space`, which admission picked, as `work`
    /// counts it: for a new bid, or for a win that came too late for its
    /// bid's room. The caller holds the queue's gate, so the next admission
    /// counts the room.
    pub async fn hold_pooled(
        &self,
        (space, repository): (&SpaceId, Option<RepositoryId>),
        blocker_revision: u64,
        work: Work,
    ) -> Result<()> {
        if let Some(task) = self.late_wins.get(space) {
            return (self.store)
                .write(move |tx| {
                    claims::readmit(tx, &task, work);
                    Ok(())
                })
                .await;
        }
        let task = (self.offered.task(space))
            .with_context(|| format!("the hub offers the task of space {space} no more"))?;
        let bid = BidId::generate();
        // First, so the claim never holds room without an end to it.
        self.holds.begin(&bid, &task);
        let (space, claimed) = (space.clone(), bid.clone());
        let held = (self.store)
            .write(move |tx| {
                let picked = (&space, repository.as_ref());
                claims::bid(tx, picked, blocker_revision, work, claimed);
                Ok(())
            })
            .await;
        if held.is_err() {
            self.holds.end(&bid);
        }
        held
    }

    pub fn open_bids(&self) -> Vec<OpenBid> {
        (claims::bidding(&self.store.state()).into_iter())
            .filter_map(|claimed| {
                Some(OpenBid {
                    task: self.holds.task(claimed.bid.as_ref()?)?,
                    space: claimed.space,
                    repository: claimed.repository,
                    work: claimed.work,
                })
            })
            .collect()
    }

    pub(crate) async fn keep_bidding(&self, daemon: &Arc<dyn Daemon>) {
        let mut changed = self.store.watch_records([super::claims_interest()]);
        let mut settling = FuturesUnordered::new();
        let mut begun = HashSet::new();
        loop {
            let state = self.store.state();
            let bidding = claims::bidding(&state);
            self.holds
                .keep(&(bidding.iter().filter_map(|claimed| claimed.bid.clone())).collect());
            for claimed in bidding.into_iter().chain(claims::expired(&state)) {
                let attempt = (claimed.space.clone(), claimed.bid.clone());
                if begun.insert(attempt.clone()) {
                    settling.push(async move {
                        self.settle_bid(&**daemon, claimed).await;
                        attempt
                    });
                }
            }
            tokio::select! {
                _ = changed.changed() => {}
                Some(attempt) = settling.next(), if !settling.is_empty() => {
                    begun.remove(&attempt);
                }
            }
        }
    }

    async fn settle_bid(&self, daemon: &dyn Daemon, claimed: Claimed) {
        if claimed.step == Step::Bidding {
            let after = decide::after_bid(self.hear_bid(daemon, &claimed).await);
            self.end_hold(daemon, &claimed, &after).await;
            match after {
                AfterBid::Win { task, bid } => {
                    log!(
                        "hub: this machine won the pooled task of space {}",
                        claimed.space
                    );
                    return self.record_win(daemon, &task, bid.as_ref()).await;
                }
                AfterBid::Lose => return,
                AfterBid::Expire => {}
            }
        }
        self.reconcile_bid(daemon, &claimed).await;
    }

    /// What came of the only call this machine makes for the bid of
    /// `claimed`, within the time it holds room for it.
    async fn hear_bid(&self, daemon: &dyn Daemon, claimed: &Claimed) -> Heard {
        let held = (claimed.bid.as_ref()).and_then(|bid| Some((bid, self.holds.until(bid)?)));
        let Some((bid, until)) = held else {
            return Heard::Nothing;
        };
        let space = &claimed.space;
        match tokio::time::timeout_at(until, self.bid(daemon, claimed, bid)).await {
            Ok(Ok(BidOutcome::Won { task, bid })) => Heard::Won { task, bid },
            Ok(Ok(BidOutcome::Lost)) => Heard::Lost,
            Ok(Err(error)) if crate::session::never_heard(&error) => {
                log!(
                    "hub: the bid for the pooled task of space {space} never reached the hub: {error:#}"
                );
                Heard::Unsent
            }
            Ok(Err(error)) => {
                log!("hub: the bid for the pooled task of space {space} failed: {error:#}");
                Heard::Nothing
            }
            Err(_) => {
                log!("hub: the bid for the pooled task of space {space} had no answer in time");
                Heard::Nothing
            }
        }
    }

    /// Record that the bid of `claimed` no longer holds its room for an
    /// answer, and wake admission where that frees it. A failed write is
    /// tried again, since nothing else frees the room.
    async fn end_hold(&self, daemon: &dyn Daemon, claimed: &Claimed, after: &AfterBid) {
        while let Err(error) = self.write_end(claimed, after).await {
            log!(
                "hub: could not record how the bid for space {} ended: {error:#}",
                claimed.space
            );
            tokio::time::sleep(LOOK_EVERY).await;
        }
        if let Some(bid) = &claimed.bid {
            self.holds.end(bid);
        }
        if matches!(after, AfterBid::Lose) {
            self.lost_offer(&claimed.space);
        }
        if !matches!(after, AfterBid::Win { .. }) {
            daemon.queue().wake_admission();
        }
    }

    async fn write_end(&self, claimed: &Claimed, after: &AfterBid) -> Result<()> {
        let live = self.holds.live();
        let (space, bid, after) = (claimed.space.clone(), claimed.bid.clone(), after.clone());
        (self.store)
            .write(move |tx| {
                match (after, &bid) {
                    (AfterBid::Win { task, bid: granted }, Some(bid)) => {
                        claims::win(tx, (&task, bid), granted.as_ref(), &live);
                    }
                    (AfterBid::Win { .. } | AfterBid::Expire, _) => {
                        claims::expire(tx, &space, bid.as_ref());
                    }
                    (AfterBid::Lose, _) => claims::lose(tx, &space, bid.as_ref()),
                }
                Ok(())
            })
            .await
    }

    /// Ask the hub how the expired bid of `claimed` ended until it says so,
    /// or until the claim no longer waits for its word.
    async fn reconcile_bid(&self, daemon: &dyn Daemon, claimed: &Claimed) {
        let mut failing = None;
        while self.waits_for_word(claimed) {
            let heard = self.withdraw(daemon, &claimed.space, claimed.bid.as_ref());
            match heard.await {
                Ok(BidOutcome::Lost) => {
                    let lost = self.write_end(claimed, &AfterBid::Lose).await;
                    if lost.is_ok() {
                        return self.lost_offer(&claimed.space);
                    }
                }
                Ok(BidOutcome::Won { task, bid }) => {
                    self.record_win(daemon, &task, bid.as_ref()).await;
                }
                Err(error) => {
                    let message = format!("{error:#}");
                    if failing.as_ref() != Some(&message) {
                        log!(
                            "hub: could not learn how the bid for space {} ended: {message}",
                            claimed.space
                        );
                    }
                    failing = Some(message);
                }
            }
            if self.waits_for_word(claimed) {
                tokio::time::sleep(LOOK_EVERY).await;
            }
        }
    }

    fn waits_for_word(&self, claimed: &Claimed) -> bool {
        claims::claimed(&self.store.state(), &claimed.space)
            .is_some_and(|kept| kept.step == Step::Expired && kept.bid == claimed.bid)
    }

    /// Record the task its bid won here. A look at the pool may have
    /// recorded it meanwhile, which leaves nothing to do.
    async fn record_win(&self, daemon: &dyn Daemon, task: &PooledTask, bid: Option<&BidId>) {
        let recorded = async {
            let _turn = self.pool_turn.lock().await;
            let kept = claims::claimed(&self.store.state(), &task.space);
            if !kept.is_some_and(|kept| decide::records_win(&kept, bid)) {
                return Ok(());
            }
            // Its hand-over carries no start it has yet to record.
            if self.going_dark() && task.handover().is_none() {
                return self.return_task(daemon, &task.space).await;
            }
            self.record_granted(daemon, task, bid).await
        };
        if let Err(error) = recorded.await {
            // The grant stands, so the next look at the pool tries again.
            log!(
                "hub: could not record the pooled task of space {}: {error:#}",
                task.space
            );
        }
        self.offered.wake.notify_one();
    }

    /// Put `task`, won after its bid's room was given up, through admission
    /// as it stands now, which displaces nothing for it. Returns whether it
    /// holds room again.
    pub(super) async fn admit_late(&self, daemon: &dyn Daemon, task: &PooledTask) -> Result<bool> {
        let space = &task.space;
        self.late_wins.add(task);
        let admitted = daemon.queue().admit_now().await;
        // Before the step is read, so no later admission takes it.
        self.late_wins.take(space);
        admitted?;
        let admitted = claims::step_of(&self.store.state(), space) == Some(Step::Claimed);
        if !admitted {
            log!("hub: no room is left for the pooled task of space {space}, won late");
        }
        Ok(admitted)
    }

    /// Give the task of `space`, which this machine won and did not start,
    /// back to the hub's pool, then forget its claim. The claim first says
    /// so, since the hub may take the task back however long after the call.
    pub(super) async fn return_task(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        let returned = space.clone();
        (self.store)
            .write(move |tx| {
                claims::set(tx, &returned, Step::Returning);
                Ok(())
            })
            .await?;
        self.unclaim(daemon, space).await?;
        self.forget_claim(space).await?;
        self.lost_offer(space);
        Ok(())
    }

    /// Take the offer of `space` out until the hub's offers are read again,
    /// so admission makes no other bid for a task the hub gave away.
    fn lost_offer(&self, space: &SpaceId) {
        self.offered.drop_offer(space);
        self.offered.wake.notify_one();
    }

    async fn bid(&self, daemon: &dyn Daemon, claimed: &Claimed, bid: &BidId) -> Result<BidOutcome> {
        let space = &claimed.space;
        let blocker_revision = claimed.blocker_revision;
        let capacity = daemon.queue().queue_room().await?;
        let seed_delay = (claimed.repository.as_ref())
            .and_then(|repository| self.seed_delay(daemon, repository));
        if self.is_hub(daemon) {
            let joining = Joining {
                id: bid.clone(),
                bid: Bid {
                    machine: self.own_member().await?,
                    capacity,
                    seed_delay,
                },
                revision: blocker_revision,
                link: None,
            };
            return self.record_bid(daemon, space, joining).await;
        }
        let call = Call::Bid {
            bid: bid.clone(),
            space: space.clone(),
            blocker_revision,
            capacity,
            seed_delay,
        };
        bid_outcome(self.through_hub(call).await?)
    }

    /// Ask the hub how the bid `bid` for `space` ended, withdrawing it
    /// where it won nothing.
    pub(super) async fn withdraw(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        bid: Option<&BidId>,
    ) -> Result<BidOutcome> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_withdrawal((&own, None), space, bid).await;
        }
        let call = Call::WithdrawBid {
            space: space.clone(),
            bid: bid.cloned(),
        };
        bid_outcome(self.through_hub(call).await?)
    }
}

fn bid_outcome(reply: Reply) -> Result<BidOutcome> {
    match reply {
        Reply::Bid(outcome) => Ok(outcome),
        reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
    }
}

#[cfg(test)]
mod tests;
