use std::collections::HashMap;

use anyhow::{Result, anyhow};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::pool::{BidOutcome, PoolEntry},
    placement::snapshot::Snapshot,
};
use shoal_schedule::placement::pool::{Arbitration, Bid, WINDOW, arbitrate, arbitrate_job};
use tokio::{
    sync::{Mutex, oneshot},
    time::Instant,
};

use super::decide::{self, Followed, Standing};
use super::records;
use crate::{Hub, daemon::Daemon, log, placement::placed_machines, time::UnixTime};
use waiting::{Waiting, waiting};

#[derive(Default)]
pub(crate) struct Bids(Mutex<HashMap<SpaceId, Window>>);

struct Window {
    opened: Instant,
    bids: Vec<Pending>,
}

struct Pending {
    bid: Bid,
    revision: u64,
    /// None once its call answered pending.
    sender: Option<oneshot::Sender<BidOutcome>>,
}

impl Window {
    /// Take the bid of `machine` out, answering it lost where its call
    /// still waits; whether no bid is left.
    fn withdraw(&mut self, machine: &MemberId) -> bool {
        let (withdrawn, kept): (Vec<_>, Vec<_>) = (std::mem::take(&mut self.bids).into_iter())
            .partition(|pending| &pending.bid.machine == machine);
        self.bids = kept;
        for sender in withdrawn.into_iter().filter_map(|pending| pending.sender) {
            let _ = sender.send(BidOutcome::Lost);
        }
        self.bids.is_empty()
    }
}

impl Hub {
    /// A bid waits at most [`WINDOW`] for its answer: past that, while the
    /// window stays open, as for a warmer seed, its call answers pending and
    /// the bid stays in the window.
    pub(crate) async fn record_bid(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        revision: u64,
        bid: Bid,
    ) -> Result<BidOutcome> {
        if let Some(settled) = self.settled_bid(&bid.machine, space).await? {
            return Ok(settled);
        }
        let machine = bid.machine.clone();
        let (mut outcome, opened) = self.join_window(space, revision, bid).await;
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

    async fn join_window(
        &self,
        space: &SpaceId,
        revision: u64,
        bid: Bid,
    ) -> (oneshot::Receiver<BidOutcome>, Instant) {
        let (sender, outcome) = oneshot::channel();
        let mut windows = self.bids.0.lock().await;
        let window = (windows.entry(space.clone())).or_insert_with(|| Window {
            opened: Instant::now(),
            bids: Vec::new(),
        });
        window.bids.retain(|kept| kept.bid.machine != bid.machine);
        window.bids.push(Pending {
            bid,
            revision,
            sender: Some(sender),
        });
        (outcome, window.opened)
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

    /// Withdraw every kept bid of `machine`, whose link ended. Its call
    /// went with the link, and its next look at the pool may drop the
    /// claim, so a kept bid must not count again once it reconnects; a
    /// claim it keeps bids anew.
    pub(crate) async fn withdraw_bids_of(&self, machine: &MemberId) {
        let mut windows = self.bids.0.lock().await;
        windows.retain(|_, window| !window.withdraw(machine));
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
        let window = windows.get_mut(space);
        let bids = window.into_iter().flat_map(|window| window.bids.iter_mut());
        for pending in bids.filter(|pending| &pending.bid.machine == machine) {
            pending.sender = None;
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
        reject_ineligible(window, revision, followed.as_ref());
        if window.bids.is_empty() {
            windows.remove(space);
            return Ok(None);
        }
        let bids: Vec<Bid> = window
            .bids
            .iter()
            .map(|pending| pending.bid.clone())
            .collect();
        let (snapshot, scarce) = self.bid_snapshot(daemon, &entry).await?;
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
        let task = self.grant_pooled(space, &winner, revision).await?;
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
        machine: &MemberId,
        revision: u64,
    ) -> Result<Option<shoal_protocol::hub::pool::PooledTask>> {
        let _held = self.hold_assignees(space).await?;
        let (space, machine) = (space.clone(), machine.clone());
        let now = UnixTime::now();
        let others = self.records.clone();
        let granted = (self.store)
            .write(move |tx| {
                let task = records::claim_at(tx, &space, &machine, revision, now)?;
                (task.map(|task| super::assignees::carry(tx, others.links(), task))).transpose()
            })
            .await?;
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
    let mut task = task;
    for Pending { bid, sender, .. } in window.into_iter().flat_map(|window| window.bids) {
        let outcome = match winner == Some(&bid.machine) {
            true => won_or_lost(task.take()),
            false => BidOutcome::Lost,
        };
        // A bidder that stopped waiting asks again, and its grant stands.
        if let Some(sender) = sender {
            let _ = sender.send(outcome);
        }
    }
}

fn reject_ineligible(window: &mut Window, revision: u64, followed: Option<&Followed>) {
    let (kept, lost): (Vec<_>, Vec<_>) =
        (std::mem::take(&mut window.bids).into_iter()).partition(|pending| {
            pending.revision == revision && decide::runs_following(followed, &pending.bid.machine)
        });
    window.bids = kept;
    for sender in lost.into_iter().filter_map(|pending| pending.sender) {
        let _ = sender.send(BidOutcome::Lost);
    }
}

fn won_or_lost(task: Option<shoal_protocol::hub::pool::PooledTask>) -> BidOutcome {
    match task {
        Some(task) => BidOutcome::Won {
            task: Box::new(task),
        },
        None => BidOutcome::Lost,
    }
}

#[cfg(test)]
mod tests;
mod waiting;
