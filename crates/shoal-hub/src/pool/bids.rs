//! As the hub: the bids machines make for pooled starts their admission
//! picked. The hub collects a start's bids over one short window and
//! grants it as `shoal_schedule::placement::pool::arbitrate` decides, at
//! once where it can; `docs/design/hub.md#bids` says why.
use std::{collections::HashMap, time::Duration};

use anyhow::{Result, anyhow};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::pool::{BidOutcome, PoolEntry};
use shoal_schedule::placement::{
    pool::{Arbitration, Bid, arbitrate, scarcity},
    snapshot::{Capacity, Snapshot},
};
use tokio::{
    sync::{Mutex, oneshot},
    time::Instant,
};

use super::records;
use crate::{Hub, daemon::Daemon, log, placement::placed_machines, time::UnixTime};

/// How long the hub collects the bids for a start before it grants the
/// best-ranked bidder: long enough for the machines that read the same
/// offer to bid, short beside how long a start takes.
pub(crate) const WINDOW: Duration = Duration::from_secs(2);

/// The windows of the starts that bids wait for, by space.
#[derive(Default)]
pub(crate) struct Bids(Mutex<HashMap<SpaceId, Window>>);

/// The bids for one start, each with where its answer goes, and when the
/// window closes.
struct Window {
    closes: Instant,
    bids: Vec<(Bid, oneshot::Sender<BidOutcome>)>,
}

impl Hub {
    /// As the hub: how the bid of `machine`, of `capacity`, for the pooled
    /// start of `space` ends: won at once where the hub granted it the
    /// start before or may grant it now, else once the window closes.
    pub(crate) async fn record_bid(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        space: &SpaceId,
        capacity: Capacity,
    ) -> Result<BidOutcome> {
        if let Some(standing) = self.standing_bid(machine, space).await? {
            return Ok(standing);
        }
        let (outcome, closes) = self.join_window(machine, space, capacity).await;
        let mut outcome = outcome;
        self.arbitrate_bids(daemon, space, false).await?;
        if let Ok(answered) = tokio::time::timeout_at(closes, &mut outcome).await {
            return answered.map_err(|_| anyhow!("the hub dropped the bid for space {space}"));
        }
        self.arbitrate_bids(daemon, space, true).await?;
        (outcome.await).map_err(|_| anyhow!("the hub dropped the bid for space {space}"))
    }

    /// How a bid of `machine` for `space` stands before it joins a window:
    /// won where the hub granted it the start, lost where another machine
    /// has it, it left the pool or it is a CI job, and none while it waits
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
                // A CI job goes by claims instead.
                let entry = records::entry_of(&tx.state(), &space);
                let Some(entry) = entry.filter(|entry| entry.task.job().is_none()) else {
                    return Ok(Some(BidOutcome::Lost));
                };
                match entry.grant {
                    None => Ok(None),
                    Some(grant) if grant.machine == machine => {
                        let task = records::claim(tx, &space, &machine, now)?;
                        Ok(Some(won_or_lost(task)))
                    }
                    Some(_) => Ok(Some(BidOutcome::Lost)),
                }
            })
            .await
    }

    /// Add the bid of `machine` for `space` to its window, opening one,
    /// and return where its outcome comes and when the window closes. A
    /// machine's earlier bid in the window loses to its new one.
    async fn join_window(
        &self,
        machine: &MemberId,
        space: &SpaceId,
        capacity: Capacity,
    ) -> (oneshot::Receiver<BidOutcome>, Instant) {
        let (sender, outcome) = oneshot::channel();
        let mut windows = self.bids.0.lock().await;
        let window = (windows.entry(space.clone())).or_insert_with(|| Window {
            closes: Instant::now() + WINDOW,
            bids: Vec::new(),
        });
        window.bids.retain(|(bid, _)| &bid.machine != machine);
        // No bid says yet whether its machine must displace running work.
        let bid = Bid {
            machine: machine.clone(),
            capacity,
            displaces: false,
        };
        window.bids.push((bid, sender));
        (outcome, window.closes)
    }

    /// Grant the start of `space` to the bidder the arbitration picks, once
    /// its window has `closed` or at once where it may, and answer every
    /// bid of the window.
    async fn arbitrate_bids(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        closed: bool,
    ) -> Result<()> {
        let mut windows = self.bids.0.lock().await;
        let Some(window) = windows.get(space) else {
            return Ok(());
        };
        let bids: Vec<Bid> = window.bids.iter().map(|(bid, _)| bid.clone()).collect();
        let Some(entry) = self.pool_entry(space).await? else {
            answer(windows.remove(space), None, None);
            return Ok(());
        };
        let (snapshot, scarce) = self.bid_snapshot(daemon, &entry).await?;
        let Arbitration::Grant(winner) = arbitrate(&snapshot, &bids, scarce, closed) else {
            return Ok(());
        };
        let task = self.grant_pooled(space, &winner).await?;
        log!(
            "hub: granted the pooled start of space {space} to machine {winner} among {} bids",
            bids.len()
        );
        answer(windows.remove(space), Some(&winner), task);
        Ok(())
    }

    /// The snapshot the bids for `entry` are arbitrated over: the connected
    /// machines as each last reported, with how many joined machines fit
    /// its task.
    async fn bid_snapshot(
        &self,
        daemon: &dyn Daemon,
        entry: &PoolEntry,
    ) -> Result<(Snapshot, u32)> {
        let members = self.local_hub_overview(daemon).await?.members;
        let request = &entry.task.request;
        let origin = request.origin.as_deref();
        let joined = self.last_reported(&members, origin);
        let snapshot = Snapshot {
            request: request.clone(),
            machines: placed_machines(members.iter(), origin),
        };
        Ok((snapshot, scarcity(request, &joined)))
    }

    /// The pool's entry of `space`, none once it left the pool.
    pub(super) async fn pool_entry(&self, space: &SpaceId) -> Result<Option<PoolEntry>> {
        Ok(records::entry_of(&self.store.state(), space))
    }

    /// Grant `machine` the pooled start of `space`, returning its task;
    /// none where another machine has it or it left the pool.
    pub(super) async fn grant_pooled(
        &self,
        space: &SpaceId,
        machine: &MemberId,
    ) -> Result<Option<shoal_protocol::hub::pool::PooledTask>> {
        let (space, machine) = (space.clone(), machine.clone());
        let now = UnixTime::now();
        let granted = (self.store)
            .write(move |tx| records::claim(tx, &space, &machine, now))
            .await?;
        self.pool_changed();
        Ok(granted)
    }

    /// Lose every bid that waits for the start of `space`, which the hub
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
        let _ = sender.send(outcome);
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
