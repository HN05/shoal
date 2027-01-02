use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow};
use shoal_ids::{bid_ids::BidId, member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::pool::{BidOutcome, PoolEntry, PooledTask},
    placement::snapshot::Snapshot,
};
use shoal_schedule::placement::pool::{Arbitration, WINDOW, arbitrate, arbitrate_job, takes_part};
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
use window::{Joining, Window, won_or_lost};

/// Who had the hub grant a pooled task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum GrantedBy {
    Bid(BidId),
    /// The user, who asked for it at once.
    User,
}

impl GrantedBy {
    fn bid(&self) -> Option<&BidId> {
        match self {
            Self::Bid(bid) => Some(bid),
            Self::User => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct Bids(Mutex<Open>);

#[derive(Default)]
struct Open {
    windows: HashMap<SpaceId, Window>,
    /// The bids their machines withdrew before they came, by the link that
    /// may still bring them.
    withdrawn: HashMap<(MemberId, u64), HashSet<BidId>>,
}

impl Open {
    fn take_withdrawn(&mut self, machine: &MemberId, link: Option<u64>, bid: &BidId) -> bool {
        let withdrawn = link.and_then(|link| self.withdrawn.get_mut(&(machine.clone(), link)));
        withdrawn.is_some_and(|withdrawn| withdrawn.remove(bid))
    }
}

impl Hub {
    /// The bid came on `link`, none for the hub's own. Its answer waits at
    /// most until its task's window closes.
    pub(crate) async fn record_bid(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        joining: Joining,
    ) -> Result<BidOutcome> {
        let machine = joining.bid.machine.clone();
        if let Some(settled) = self.standing_bid(&machine, space).await? {
            return Ok(settled);
        }
        let Some((mut outcome, opened)) = self.join_window(space, joining).await else {
            return Ok(BidOutcome::Lost);
        };
        self.arbitrate_bids(daemon, space).await?;
        let answered = match tokio::time::timeout_at(opened + WINDOW, &mut outcome).await {
            Ok(answered) => answered,
            Err(_) => {
                self.arbitrate_bids(daemon, space).await?;
                outcome.await
            }
        };
        match answered.map_err(|_| anyhow!("the hub dropped the bid for space {space}"))? {
            won @ BidOutcome::Won { .. } => Ok(won),
            // A call cut off between its grant and its answers leaves the
            // grant's word to the pool's record.
            BidOutcome::Lost => {
                let settled = self.standing_bid(&machine, space).await?;
                Ok(settled.unwrap_or(BidOutcome::Lost))
            }
        }
    }

    /// How the bid `bid` of `machine` for `space` ended, withdrawing it where
    /// it won nothing. It came on `link`, or may still come on it.
    pub(crate) async fn record_withdrawal(
        &self,
        (machine, link): (&MemberId, Option<u64>),
        space: &SpaceId,
        bid: Option<&BidId>,
    ) -> Result<BidOutcome> {
        self.withdraw_bid((machine, link), space, bid).await;
        let settled = self.standing_bid(machine, space).await?;
        Ok(settled.unwrap_or(BidOutcome::Lost))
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
                    Standing::Granted { revision, bid } => {
                        let granted = (&machine, bid.as_ref());
                        let task = records::claim_at(tx, &space, granted, revision, now)?;
                        Ok(Some(won_or_lost(task, bid)))
                    }
                }
            })
            .await
    }

    /// None where its link is no longer open or its machine withdrew it.
    async fn join_window(
        &self,
        space: &SpaceId,
        joining: Joining,
    ) -> Option<(oneshot::Receiver<BidOutcome>, Instant)> {
        let mut open = self.bids.0.lock().await;
        // Check under the lock: a link that ends leaves `links` before it
        // takes the lock to withdraw its bids, so a bid that joins here
        // goes with its link.
        let (machine, link) = (&joining.bid.machine, joining.link);
        if !self.link_open(machine, link) || open.take_withdrawn(machine, link, &joining.id) {
            return None;
        }
        open.windows.retain(|_, window| !window.spent());
        let window = (open.windows.entry(space.clone())).or_insert_with(Window::opened_now);
        Some((window.join(joining), window.opened))
    }

    /// Whether `machine`'s bid that came on `link` may join a window: the
    /// hub's own, or one whose link is still the machine's open link.
    fn link_open(&self, machine: &MemberId, link: Option<u64>) -> bool {
        link.is_none_or(|link| self.links.token(machine) == Some(link))
    }

    /// Take `bid` of `machine` out of the window of `space`, so no later
    /// arbitration grants it the task. One that has yet to come on `link` is
    /// refused as it comes.
    pub(super) async fn withdraw_bid(
        &self,
        (machine, link): (&MemberId, Option<u64>),
        space: &SpaceId,
        bid: Option<&BidId>,
    ) {
        let Some(bid) = bid else {
            return;
        };
        let mut open = self.bids.0.lock().await;
        let left = (open.windows.get_mut(space)).is_some_and(|window| window.withdraw(bid));
        if let Some(link) = link.filter(|_| !left) {
            let withdrawn = open.withdrawn.entry((machine.clone(), link)).or_default();
            withdrawn.insert(bid.clone());
        }
    }

    /// Withdraw every bid of `machine` that came on `link`, which ended and
    /// took their calls with it.
    pub(crate) async fn withdraw_link_bids(&self, machine: &MemberId, link: u64) {
        let mut open = self.bids.0.lock().await;
        for window in open.windows.values_mut() {
            window.withdraw_link(machine, link);
        }
        open.withdrawn.remove(&(machine.clone(), link));
    }

    /// Withdraw every bid this machine made of its own as the hub, which
    /// came on no link, so none outlives the claim that made it once the
    /// hub's role ends.
    pub(super) async fn withdraw_own_bids(&self) {
        let mut open = self.bids.0.lock().await;
        for window in open.windows.values_mut() {
            window.withdraw_where(|_, link| link.is_none());
        }
    }

    /// Grant the task of `space` where its bids decide it now, answering
    /// them. Its window decides it at the latest once it closes.
    async fn arbitrate_bids(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        let mut open = self.bids.0.lock().await;
        let windows = &mut open.windows;
        if (windows.get(space)).is_none_or(Window::is_empty) {
            return Ok(());
        }
        let entry = self.pool_entry(space).await?;
        let Some(entry) = entry.filter(decide::takes_bids) else {
            lose(windows.remove(space));
            return Ok(());
        };
        let followed = self.followed_space(daemon, &entry).await?;
        let revision = entry.task.blocker_revision();
        let (snapshot, scarce) = self.bid_snapshot(daemon, &entry).await?;
        let Some(window) = windows.get_mut(space) else {
            return Ok(());
        };
        reject_ineligible(window, revision, followed.as_ref());
        window.withdraw_where(|bid, _| !takes_part(&snapshot, bid));
        if window.is_empty() {
            return Ok(());
        }
        let (bids, elapsed) = (window.bids(), window.opened.elapsed());
        let arbitration = match entry.task.job() {
            None => arbitrate(&snapshot, &bids, scarce, elapsed),
            Some(_) => {
                let policy = self.config.current().machine.hub.placement;
                arbitrate_job(&snapshot, &bids, (scarce, elapsed), policy)
            }
        };
        let winner = match arbitration {
            Arbitration::Wait => return Ok(()),
            Arbitration::Leave => None,
            Arbitration::Grant(winner) => window.id_of(&winner).map(|bid| (winner, bid)),
        };
        let Some((winner, bid)) = winner else {
            lose(windows.remove(space));
            return Ok(());
        };
        let by = GrantedBy::Bid(bid.clone());
        let task = self.grant_pooled(space, (&winner, by), revision).await?;
        if task.is_some() {
            log!(
                "hub: granted the pooled task of space {space} to machine {winner} among {} bids",
                bids.len()
            );
        }
        if let Some(window) = windows.remove(space) {
            window.answer(&bid, task);
        }
        Ok(())
    }

    async fn bid_snapshot(
        &self,
        daemon: &dyn Daemon,
        entry: &PoolEntry,
    ) -> Result<(Snapshot, u32)> {
        let members = self.local_hub_overview(daemon).await?.members;
        let request = &entry.task.request;
        let origin = request.origin.as_ref();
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
                let granted = (&machine, by.bid());
                let Some(task) = records::claim_at(tx, &space, granted, revision, now)? else {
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
                    GrantedBy::Bid(_) => task,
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
        lose(self.bids.0.lock().await.windows.remove(space));
    }
}

fn lose(window: Option<Window>) {
    if let Some(mut window) = window {
        window.withdraw_where(|_, _| true);
    }
}

/// Lose each bid of `window` made under an older blocker `revision`, or
/// from a machine that may not run its start by the space it follows, as
/// `followed` says that space stands.
fn reject_ineligible(window: &mut Window, revision: u64, followed: Option<&Followed>) {
    window.withdraw_older(revision);
    window.withdraw_where(|bid, _| !decide::runs_following(followed, &bid.machine));
}

#[cfg(test)]
mod tests;
pub(crate) mod window;
