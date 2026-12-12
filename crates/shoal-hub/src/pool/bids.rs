use std::{collections::HashMap, time::Duration};

use anyhow::{Result, anyhow};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::pool::{BidOutcome, PoolEntry},
    placement::snapshot::Snapshot,
};
use shoal_schedule::placement::pool::{Arbitration, Bid, arbitrate, arbitrate_job};
use tokio::{
    sync::{Mutex, oneshot},
    time::Instant,
};

use super::decide::{self, Followed};
use super::records;
use crate::{Hub, daemon::Daemon, log, placement::placed_machines, time::UnixTime};

/// Long enough for the machines that read the same
/// offer to bid, short beside how long a start or a job takes.
pub(crate) const WINDOW: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Bids(Mutex<HashMap<SpaceId, Window>>);

struct Window {
    closes: Instant,
    bids: Vec<(Bid, oneshot::Sender<BidOutcome>)>,
}

impl Hub {
    pub(crate) async fn record_bid(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        bid: Bid,
    ) -> Result<BidOutcome> {
        if let Some(standing) = self.standing_bid(&bid.machine, space).await? {
            return Ok(standing);
        }
        let (outcome, closes) = self.join_window(space, bid).await;
        let mut outcome = outcome;
        self.arbitrate_bids(daemon, space, false).await?;
        if let Ok(answered) = tokio::time::timeout_at(closes, &mut outcome).await {
            return answered.map_err(|_| anyhow!("the hub dropped the bid for space {space}"));
        }
        self.arbitrate_bids(daemon, space, true).await?;
        (outcome.await).map_err(|_| anyhow!("the hub dropped the bid for space {space}"))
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
                let Some(entry) = records::entry_of(&tx.state(), &space) else {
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

    async fn join_window(
        &self,
        space: &SpaceId,
        bid: Bid,
    ) -> (oneshot::Receiver<BidOutcome>, Instant) {
        let (sender, outcome) = oneshot::channel();
        let mut windows = self.bids.0.lock().await;
        let window = (windows.entry(space.clone())).or_insert_with(|| Window {
            closes: Instant::now() + WINDOW,
            bids: Vec::new(),
        });
        window.bids.retain(|(kept, _)| kept.machine != bid.machine);
        window.bids.push((bid, sender));
        (outcome, window.closes)
    }

    async fn arbitrate_bids(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        closed: bool,
    ) -> Result<()> {
        let mut windows = self.bids.0.lock().await;
        if !windows.contains_key(space) {
            return Ok(());
        }
        let Some(entry) = self.pool_entry(space).await? else {
            answer(windows.remove(space), None, None);
            return Ok(());
        };
        let followed = self.followed_space(daemon, &entry).await?;
        let Some(window) = windows.get_mut(space) else {
            return Ok(());
        };
        lose_unfollowing(window, followed.as_ref());
        if window.bids.is_empty() {
            windows.remove(space);
            return Ok(());
        }
        let bids: Vec<Bid> = window.bids.iter().map(|(bid, _)| bid.clone()).collect();
        let (snapshot, scarce) = self.bid_snapshot(daemon, &entry).await?;
        let arbitration = match entry.task.job() {
            None => arbitrate(&snapshot, &bids, scarce, closed),
            Some(_) => {
                let policy = self.config.current().machine.hub.placement;
                arbitrate_job(&snapshot, &bids, (scarce, closed), policy)
            }
        };
        let Arbitration::Grant(winner) = arbitration else {
            return Ok(());
        };
        let task = self.grant_pooled(space, &winner).await?;
        log!(
            "hub: granted the pooled task of space {space} to machine {winner} among {} bids",
            bids.len()
        );
        answer(windows.remove(space), Some(&winner), task);
        Ok(())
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
        let snapshot = Snapshot {
            request: request.clone(),
            machines: placed_machines(members.iter(), origin),
        };
        let labels = self.runner_labels.current();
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
        let whereabouts = self.whereabouts(&directory, [&entry.task]);
        Ok(Some(decide::followed(&whereabouts, source)))
    }

    pub(super) async fn pool_entry(&self, space: &SpaceId) -> Result<Option<PoolEntry>> {
        Ok(records::entry_of(&self.store.state(), space))
    }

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
    for (bid, sender) in window.into_iter().flat_map(|window| window.bids) {
        let outcome = match winner == Some(&bid.machine) {
            true => won_or_lost(task.take()),
            false => BidOutcome::Lost,
        };
        // A bidder that stopped waiting asks again, and its grant stands.
        let _ = sender.send(outcome);
    }
}

/// Lose each bid of `window` from a machine that may not run its start by
/// the space it follows, as `followed` says that space stands.
fn lose_unfollowing(window: &mut Window, followed: Option<&Followed>) {
    let (kept, lost): (Vec<_>, Vec<_>) = (std::mem::take(&mut window.bids).into_iter())
        .partition(|(bid, _)| decide::runs_following(followed, &bid.machine));
    window.bids = kept;
    for (_, sender) in lost {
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
