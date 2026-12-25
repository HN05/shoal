use std::collections::HashMap;

use anyhow::{Result, anyhow};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::pool::{BidOutcome, PoolEntry, PooledTask},
    placement::snapshot::Snapshot,
};
use shoal_schedule::placement::pool::{
    Arbitration, Bid, WINDOW, arbitrate, arbitrate_job, takes_part,
};
use tokio::{
    sync::{Mutex, oneshot},
    time::Instant,
};

use super::decide::{self, Followed, Standing};
use super::records;
use crate::{
    Hub, daemon::Daemon, follow_ups::FollowUps, log, packages::handovers,
    placement::placed_machines, time::UnixTime,
};
use waiting::{Waiting, waiting};
use window::{Window, won_or_lost};

/// Who had the hub grant a pooled task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GrantedBy {
    Bid,
    /// The user, who asked for it at once.
    User,
}

#[derive(Default)]
pub(crate) struct Bids(Mutex<HashMap<SpaceId, Window>>);

impl Hub {
    /// A bid waits at most [`WINDOW`] for its answer: past that, while the
    /// window stays open, as for a warmer seed, its call answers pending and
    /// the bid stays in the window.
    /// The bid came on `link`, none for the hub's own.
    pub(crate) async fn record_bid(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        revision: u64,
        (bid, link): (Bid, Option<u64>),
    ) -> Result<BidOutcome> {
        if let Some(settled) = self.settled_bid(&bid.machine, space).await? {
            return Ok(settled);
        }
        let machine = bid.machine.clone();
        let joined = self.join_window(space, revision, (bid, link)).await;
        let Some((mut outcome, opened)) = joined else {
            return Ok(BidOutcome::Lost);
        };
        let answer_by = Instant::now() + WINDOW;
        let dropped = || anyhow!("the hub dropped the bid for space {space}");
        while let Some(closes) = self.arbitrate_bids(daemon, space, opened.elapsed()).await? {
            let wait = waiting(opened + closes, answer_by, Instant::now());
            if let Ok(answered) = tokio::time::timeout_at(wait.until(), &mut outcome).await {
                return answered.map_err(|_| dropped());
            }
            if let Waiting::Pending(_) = wait {
                return Ok(self.keep_pending(space, &machine, outcome).await);
            }
        }
        (outcome.await).map_err(|_| dropped())
    }

    /// Withdraws the machine's kept bid where its bid ends before it joins
    /// a window: its claim goes with a loss, so the kept bid must win
    /// nothing after a `shoal resume`.
    pub(super) async fn settled_bid(
        &self,
        machine: &MemberId,
        space: &SpaceId,
    ) -> Result<Option<BidOutcome>> {
        let settled = self.standing_bid(machine, space).await?;
        if settled.is_some() {
            self.withdraw_bid(machine, space).await;
        }
        Ok(settled)
    }

    async fn standing_bid(
        &self,
        machine: &MemberId,
        space: &SpaceId,
    ) -> Result<Option<BidOutcome>> {
        let (machine, space) = (machine.clone(), space.clone());
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| {
                let entry = records::entry_of(&tx.state(), &space);
                match decide::standing(entry.as_ref(), &machine) {
                    Standing::Open => Ok(None),
                    Standing::Lost => Ok(Some(BidOutcome::Lost)),
                    Standing::Granted { revision } => {
                        let task = records::claim_at(tx, &space, &machine, revision, now)?;
                        Ok(Some(won_or_lost(task)))
                    }
                }
            })
            .await
    }

    /// None where its link is no longer open.
    pub(super) async fn join_window(
        &self,
        space: &SpaceId,
        revision: u64,
        (bid, link): (Bid, Option<u64>),
    ) -> Option<(oneshot::Receiver<BidOutcome>, Instant)> {
        let mut windows = self.bids.0.lock().await;
        // Check under the lock: a link that ends leaves `links` before it
        // takes the lock to withdraw its bids, so a bid that joins here
        // goes with its link.
        if !self.link_open(&bid.machine, link) {
            return None;
        }
        let window = (windows.entry(space.clone())).or_insert_with(Window::opened_now);
        Some((window.join(bid, revision, link), window.opened))
    }

    /// Whether `machine`'s bid that came on `link` may join a window: the
    /// hub's own, or one whose link is still the machine's open link.
    fn link_open(&self, machine: &MemberId, link: Option<u64>) -> bool {
        link.is_none_or(|link| self.links.token(machine) == Some(link))
    }

    /// Take the bid of `machine` out of the window of `space`, as when the
    /// machine gives its claim of the task back, so no later arbitration
    /// grants it the task.
    pub(super) async fn withdraw_bid(&self, machine: &MemberId, space: &SpaceId) {
        let mut windows = self.bids.0.lock().await;
        let emptied = (windows.get_mut(space)).is_some_and(|window| window.withdraw(machine));
        if emptied {
            windows.remove(space);
        }
    }

    /// Withdraw every kept bid of `machine` that came on `link`, which
    /// ended. Its call went with the link, and its next look at the pool may
    /// drop the claim, so such a bid must not count again once the machine
    /// reconnects; a claim it keeps bids anew, on its new link.
    pub(crate) async fn withdraw_link_bids(&self, machine: &MemberId, link: u64) {
        let mut windows = self.bids.0.lock().await;
        windows.retain(|_, window| !window.withdraw_link(machine, link));
    }

    /// Withdraw every bid this machine kept of its own as the hub, which
    /// came on no link, so none outlives the claim that made it once the
    /// hub's role ends.
    pub(super) async fn withdraw_own_bids(&self) {
        let mut windows = self.bids.0.lock().await;
        windows.retain(|_, window| !window.withdraw_where(|_, link| link.is_none()));
    }

    /// The answer to the bid of `machine` for `space` whose call stops
    /// waiting while the window stays open: its outcome where the window
    /// answered it meanwhile, else pending, keeping the bid in the window.
    async fn keep_pending(
        &self,
        space: &SpaceId,
        machine: &MemberId,
        mut outcome: oneshot::Receiver<BidOutcome>,
    ) -> BidOutcome {
        let mut windows = self.bids.0.lock().await;
        if let Ok(answered) = outcome.try_recv() {
            return answered;
        }
        if let Some(window) = windows.get_mut(space) {
            window.unanswered(machine);
        }
        BidOutcome::Pending
    }

    /// Returns how long after it opened the window closes while it stays
    /// open, none once it was answered.
    async fn arbitrate_bids(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        elapsed: std::time::Duration,
    ) -> Result<Option<std::time::Duration>> {
        let mut windows = self.bids.0.lock().await;
        if !windows.contains_key(space) {
            return Ok(None);
        }
        let entry = self.pool_entry(space).await?;
        let Some(entry) = entry.filter(decide::takes_bids) else {
            answer(windows.remove(space), None, None);
            return Ok(None);
        };
        let followed = self.followed_space(daemon, &entry).await?;
        let Some(window) = windows.get_mut(space) else {
            return Ok(None);
        };
        let revision = entry.task.blocker_revision();
        if reject_ineligible(window, revision, followed.as_ref()) {
            windows.remove(space);
            return Ok(None);
        }
        let (snapshot, scarce) = self.bid_snapshot(daemon, &entry).await?;
        let Some(window) = windows.get_mut(space) else {
            return Ok(None);
        };
        if window.withdraw_where(|bid, _| !takes_part(&snapshot, bid)) {
            windows.remove(space);
            return Ok(None);
        }
        let bids = window.bids();
        let arbitration = match entry.task.job() {
            None => arbitrate(&snapshot, &bids, scarce, elapsed),
            Some(_) => {
                let policy = self.config.current().machine.hub.placement;
                arbitrate_job(&snapshot, &bids, (scarce, elapsed), policy)
            }
        };
        let winner = match arbitration {
            Arbitration::Wait { closes } => return Ok(Some(closes)),
            Arbitration::Grant(winner) => winner,
        };
        let task = (self.grant_pooled(space, (&winner, GrantedBy::Bid), revision)).await?;
        if task.is_some() {
            log!(
                "hub: granted the pooled task of space {space} to machine {winner} among {} bids",
                bids.len()
            );
        }
        answer(windows.remove(space), Some(&winner), task);
        Ok(None)
    }

    async fn bid_snapshot(
        &self,
        daemon: &dyn Daemon,
        entry: &PoolEntry,
    ) -> Result<(Snapshot, u32)> {
        let members = self.local_hub_overview(daemon).await?.members;
        let request = &entry.task.request;
        let origin = request.origin.as_deref();
        let joined = self.last_reported(&members, origin);
        let labels = self.runner_labels.current();
        let connected = placed_machines(members.iter(), origin).into_iter();
        let snapshot = Snapshot {
            request: request.clone(),
            machines: connected
                .filter(|machine| decide::takes(&entry.task, machine, &labels))
                .collect(),
        };
        Ok((snapshot, decide::scarcity(&entry.task, &joined, &labels)))
    }

    /// Where the space `entry`'s start follows stands now, if it follows
    /// one: its source may have moved since the hub offered the start.
    async fn followed_space(
        &self,
        daemon: &dyn Daemon,
        entry: &PoolEntry,
    ) -> Result<Option<Followed>> {
        let Some(source) = entry.task.follows() else {
            return Ok(None);
        };
        let directory = self.local_directory(daemon).await?;
        Ok(Some(decide::followed(&directory, source)))
    }

    pub(super) async fn pool_entry(&self, space: &SpaceId) -> Result<Option<PoolEntry>> {
        Ok(records::entry_of(&self.store.state(), space))
    }

    pub(super) async fn grant_pooled(
        &self,
        space: &SpaceId,
        (machine, by): (&MemberId, GrantedBy),
        revision: u64,
    ) -> Result<Option<PooledTask>> {
        let _held = self.hold_assignees(space).await?;
        let (space, machine) = (space.clone(), machine.clone());
        let now = UnixTime::now();
        let others = self.records.clone();
        let (granted, follow_ups) = (self.store)
            .write(move |tx| {
                let Some(task) = records::claim_at(tx, &space, &machine, revision, now)? else {
                    return Ok((None, FollowUps::default()));
                };
                if let Some((from, _)) = task.handover() {
                    let from = from.clone();
                    let (continues, follow_ups) =
                        handovers::records::continue_won(tx, (&from, &space), &machine)?;
                    return Ok((continues.then_some(task), follow_ups));
                }
                let task = match by {
                    GrantedBy::User => records::ask_at_once(tx, task)?,
                    GrantedBy::Bid => task,
                };
                let task = super::assignees::carry(tx, others.links(), task)?;
                Ok((Some(task), FollowUps::default()))
            })
            .await?;
        self.follow_up(follow_ups);
        self.pool_changed();
        Ok(granted)
    }

    pub(super) async fn lose_bids(&self, space: &SpaceId) {
        let mut windows = self.bids.0.lock().await;
        answer(windows.remove(space), None, None);
    }
}

fn answer(
    window: Option<Window>,
    winner: Option<&MemberId>,
    task: Option<shoal_protocol::hub::pool::PooledTask>,
) {
    if let Some(window) = window {
        window.answer(winner, task);
    }
}

/// Lose each bid of `window` made under an older blocker `revision`, or
/// from a machine that may not run its start by the space it follows, as
/// `followed` says that space stands; whether no bid is left.
fn reject_ineligible(window: &mut Window, revision: u64, followed: Option<&Followed>) -> bool {
    window.withdraw_older(revision);
    window.withdraw_where(|bid, _| !decide::runs_following(followed, &bid.machine))
}

#[cfg(test)]
mod tests;
mod waiting;
mod window;
