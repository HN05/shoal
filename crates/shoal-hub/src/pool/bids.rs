//! As the hub: the bids machines make for pooled starts and CI jobs their
//! admission picked. The hub collects a task's bids over one short window
//! and grants it as `shoal_schedule::placement::pool` arbitrates them, at
//! once where it can; `docs/design/hub.md#bids` says why.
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

use super::{
    decide::{self, Standing},
    records,
};
use crate::{Hub, daemon::Daemon, log, placement::placed_machines, time::UnixTime};
use waiting::{Waiting, waiting};

/// The windows of the tasks that bids wait for, by space.
#[derive(Default)]
pub(crate) struct Bids(Mutex<HashMap<SpaceId, Window>>);

/// The bids for one task, each with where its answer goes while its call
/// waits, and when the window opened.
struct Window {
    opened: Instant,
    bids: Vec<(Bid, Option<oneshot::Sender<BidOutcome>>)>,
}

impl Window {
    /// Take the bid of `machine` out, answering it lost where its call
    /// still waits; whether no bid is left.
    fn withdraw(&mut self, machine: &MemberId) -> bool {
        let (withdrawn, kept) = (std::mem::take(&mut self.bids).into_iter())
            .partition(|(bid, _)| &bid.machine == machine);
        self.bids = kept;
        let waiting = withdrawn.into_iter().filter_map(|(_, sender)| sender);
        for sender in waiting {
            let _ = sender.send(BidOutcome::Lost);
        }
        self.bids.is_empty()
    }
}

impl Hub {
    /// As the hub: how `bid` for the pooled task of `space` ends: won at
    /// once where the hub granted its machine the task before or may grant
    /// it now, else once the window closes. A bid waits at most [`WINDOW`]
    /// for its answer: while the window stays open past that, as for a
    /// warmer seed, the bid stays in it and its call answers that it is
    /// pending.
    pub(crate) async fn record_bid(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        bid: Bid,
    ) -> Result<BidOutcome> {
        if let Some(settled) = self.settled_bid(&bid.machine, space).await? {
            return Ok(settled);
        }
        let machine = bid.machine.clone();
        let (mut outcome, opened) = self.join_window(space, bid).await;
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

    /// How a bid of `machine` for `space` ends before it joins a window, as
    /// [`Self::standing_bid`] says, withdrawing the machine's kept bid from
    /// the window where it ends there: its claim goes with a loss, so the
    /// kept bid must win nothing after a `shoal resume`.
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

    /// How a bid of `machine` for `space` stands before it joins a window:
    /// won where the hub granted it the task, lost where another machine
    /// has it, it left the pool or it is stopped, and none while it waits
    /// ungranted.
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
                    Standing::Granted => {
                        let task = records::claim(tx, &space, &machine, now)?;
                        Ok(Some(won_or_lost(task)))
                    }
                }
            })
            .await
    }

    /// Add `bid` for `space` to its window, opening one, and return where
    /// its outcome comes and when the window opened. A machine's earlier
    /// bid in the window loses to its new one.
    async fn join_window(
        &self,
        space: &SpaceId,
        bid: Bid,
    ) -> (oneshot::Receiver<BidOutcome>, Instant) {
        let (sender, outcome) = oneshot::channel();
        let mut windows = self.bids.0.lock().await;
        let window = (windows.entry(space.clone())).or_insert_with(|| Window {
            opened: Instant::now(),
            bids: Vec::new(),
        });
        window.bids.retain(|(kept, _)| kept.machine != bid.machine);
        window.bids.push((bid, Some(sender)));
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
        for (bid, sender) in bids {
            if &bid.machine == machine {
                *sender = None;
            }
        }
        BidOutcome::Pending
    }

    /// Grant the task of `space` to the bidder the arbitration picks, once
    /// its window, which opened `elapsed` ago, closes or at once where it
    /// may, and answer every bid of the window, each lost where the task left
    /// the pool or takes no bids. Returns how long after it
    /// opened the window closes while it stays open, none once it was
    /// answered.
    async fn arbitrate_bids(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        elapsed: std::time::Duration,
    ) -> Result<Option<std::time::Duration>> {
        let mut windows = self.bids.0.lock().await;
        let Some(window) = windows.get(space) else {
            return Ok(None);
        };
        let bids: Vec<Bid> = window.bids.iter().map(|(bid, _)| bid.clone()).collect();
        let entry = self.pool_entry(space).await?;
        let Some(entry) = entry.filter(decide::takes_bids) else {
            answer(windows.remove(space), None, None);
            return Ok(None);
        };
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
        let task = self.grant_pooled(space, &winner).await?;
        log!(
            "hub: granted the pooled task of space {space} to machine {winner} among {} bids",
            bids.len()
        );
        answer(windows.remove(space), Some(&winner), task);
        Ok(None)
    }

    /// The snapshot the bids for `entry` are arbitrated over: the connected
    /// machines that take its task as each last reported, with how many
    /// joined machines take it.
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

    /// The pool's entry of `space`, none once it left the pool.
    pub(super) async fn pool_entry(&self, space: &SpaceId) -> Result<Option<PoolEntry>> {
        Ok(records::entry_of(&self.store.state(), space))
    }

    /// Grant `machine` the pooled task of `space`, returning it, carrying
    /// the user's logins the hub added to its issues; none where another
    /// machine has it or it left the pool.
    pub(super) async fn grant_pooled(
        &self,
        space: &SpaceId,
        machine: &MemberId,
    ) -> Result<Option<shoal_protocol::hub::pool::PooledTask>> {
        let _held = self.hold_assignees(space).await?;
        let (space, machine) = (space.clone(), machine.clone());
        let now = UnixTime::now();
        let others = self.records.clone();
        let granted = (self.store)
            .write(move |tx| {
                let task = records::claim(tx, &space, &machine, now)?;
                (task.map(|task| super::assignees::carry(tx, others.links(), task))).transpose()
            })
            .await?;
        self.pool_changed();
        Ok(granted)
    }

    /// Lose every bid that waits for the task of `space`, which the hub
    /// granted without them.
    pub(super) async fn lose_bids(&self, space: &SpaceId) {
        let mut windows = self.bids.0.lock().await;
        answer(windows.remove(space), None, None);
    }
}

/// Answer each bid of `window`: `winner` wins `task`, where the hub granted
/// it one, and every other bid loses.
fn answer(
    window: Option<Window>,
    winner: Option<&MemberId>,
    task: Option<shoal_protocol::hub::pool::PooledTask>,
) {
    let mut task = task;
    for (bid, sender) in window.into_iter().flat_map(|window| window.bids) {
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
