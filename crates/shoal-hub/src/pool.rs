//! The hub's pool of tasks that wait unplaced until a machine claims one,
//! as `docs/design/hub.md#the-pool` describes. Each machine calls these
//! operations, which go through the hub; the hub's own machine answers them
//! itself.
use std::collections::HashSet;

use anyhow::{Result, anyhow};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    Member,
    link::{Call, Reply},
    pool::{Claimable, PoolEntry, PooledTask},
};
use shoal_schedule::placement::{
    Balanced, Placer,
    pool::claim_delay,
    snapshot::{Machine, Snapshot},
};

use crate::{Hub, daemon::Daemon, placement::placed_machines, time::UnixTime};

mod records;
mod steps;
mod tending;
mod worker;

pub(crate) use records::{forget, return_claims};

impl Hub {
    /// Keep `task` in the hub's pool, with this machine as its holder,
    /// until a machine claims it. It fails while the hub cannot be asked.
    pub async fn pool_task(&self, daemon: &dyn Daemon, task: PooledTask) -> Result<()> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_pooled(&own, task).await;
        }
        delivered(self.through_hub(Call::Pool { task }).await?)
    }

    /// The pooled tasks this machine may claim, each with how long it holds
    /// back its claim for the machines placement ranks ahead of it.
    pub async fn claimable(&self, daemon: &dyn Daemon) -> Result<Vec<Claimable>> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.claimable_for(daemon, &own).await;
        }
        match self.through_hub(Call::Claimable).await? {
            Reply::Claimable(claimable) => Ok(claimable),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// This machine's claim of the pooled task of `space`: the task, none
    /// once another machine claimed it or it left the pool.
    pub async fn claim_task(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
    ) -> Result<Option<PooledTask>> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_task_claim(&own, space).await;
        }
        let call = Call::ClaimTask {
            space: space.clone(),
        };
        match self.through_hub(call).await? {
            Reply::TaskClaimed(task) => Ok(task.map(|task| *task)),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// Return the task of `space`, which this machine claimed but cannot
    /// start, to the pool, with this machine as its holder.
    pub async fn unclaim_task(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_unclaim(&own, space).await;
        }
        let call = Call::Unclaim {
            space: space.clone(),
        };
        delivered(self.through_hub(call).await?)
    }

    /// Take the task of `space` out of the pool: this machine claimed and
    /// started it, or holds it and cancelled or removed it.
    pub async fn unpool(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_unpooled(&own, space).await;
        }
        let call = Call::Unpool {
            space: space.clone(),
        };
        delivered(self.through_hub(call).await?)
    }

    /// Withdraw the task of `space`, which this machine holds and removed,
    /// or whose launch it cancelled, after another machine claimed it.
    pub async fn withdraw(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_withdrawn(&own, space).await;
        }
        let call = Call::Withdraw {
            space: space.clone(),
        };
        delivered(self.through_hub(call).await?)
    }

    /// Every pooled task, claimed or not; none on a machine in no hub.
    pub async fn pool_entries(&self, daemon: &dyn Daemon) -> Result<Vec<PoolEntry>> {
        if self.is_hub(daemon) {
            return self.store.read(records::entries).await;
        }
        if self.this_machine(daemon).await?.is_none() {
            return Ok(Vec::new());
        }
        match self.through_hub(Call::PoolEntries).await? {
            Reply::Pool(entries) => Ok(entries),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// The spaces of the pooled tasks this machine holds unclaimed or
    /// claimed, which wait for a machine's claim or prepare one, so a
    /// hand-over leaves them to the pool; none while the hub cannot be
    /// asked.
    pub(crate) async fn pooled_here(&self, daemon: &dyn Daemon) -> HashSet<SpaceId> {
        let pooled = async {
            let Some(this) = self.this_machine(daemon).await? else {
                return Ok(HashSet::new());
            };
            let entries = self.pool_entries(daemon).await?;
            anyhow::Ok(here(entries, &this.id))
        };
        pooled.await.unwrap_or_else(|error| {
            crate::log!("hub: could not read the pool: {error:#}");
            HashSet::new()
        })
    }

    /// Record that this machine's part in the pooled start of `space` is at
    /// `step`.
    async fn set_step(&self, space: &SpaceId, step: steps::Step) -> Result<()> {
        let space = space.clone();
        (self.store)
            .write(move |tx| steps::set(tx, &space, step))
            .await
    }

    /// Forget this machine's part in the pooled start of `space`.
    async fn forget_step(&self, space: &SpaceId) -> Result<()> {
        let space = space.clone();
        self.store.write(move |tx| steps::forget(tx, &space)).await
    }

    /// The step of this machine's part in the pooled start of `space`.
    async fn step_of(&self, space: &SpaceId) -> Result<Option<steps::Step>> {
        let space = space.clone();
        self.store.read(move |db| steps::of(db, &space)).await
    }

    /// Forget the steps of the starts no entry of the pool lists any more.
    async fn forget_unlisted_steps(&self, entries: &[PoolEntry]) -> Result<()> {
        let listed: HashSet<SpaceId> = (entries.iter())
            .map(|entry| entry.task.space.clone())
            .collect();
        (self.store)
            .write(move |tx| {
                for (space, _) in steps::all(tx)? {
                    if !listed.contains(&space) {
                        steps::forget(tx, &space)?;
                    }
                }
                Ok(())
            })
            .await
    }

    /// As the hub: keep `task` with `holder` as its holder.
    pub(crate) async fn record_pooled(&self, holder: &MemberId, task: PooledTask) -> Result<()> {
        let holder = holder.clone();
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| records::put(tx, &holder, &task, now))
            .await
    }

    /// As the hub: the unclaimed tasks `machine` may claim, which it can
    /// run and placement ranks it for, each with its claim's delay.
    pub(crate) async fn claimable_for(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
    ) -> Result<Vec<Claimable>> {
        let entries = self.store.read(records::entries).await?;
        let members = self.local_hub_overview(daemon).await?.members;
        Ok(claimable(entries, &members, machine))
    }

    /// As the hub: `machine`'s claim of the task of `space`. A machine
    /// other than its holder claims the space's ID with it, as an import
    /// does, so its report of the space takes the ID over from the holder's.
    pub(crate) async fn record_task_claim(
        &self,
        machine: &MemberId,
        space: &SpaceId,
    ) -> Result<Option<PooledTask>> {
        let (machine, space) = (machine.clone(), space.clone());
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| {
                let Some((task, holder)) = records::claim(tx, &space, &machine, now)? else {
                    return Ok(None);
                };
                if holder != machine {
                    crate::directory::claim_space(tx, &machine, &space)?;
                }
                Ok(Some(task))
            })
            .await
    }

    /// As the hub: return the task of `space` that `machine` claimed.
    pub(crate) async fn record_unclaim(&self, machine: &MemberId, space: &SpaceId) -> Result<()> {
        let (machine, space) = (machine.clone(), space.clone());
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| records::unclaim(tx, &space, &machine, now))
            .await
    }

    /// As the hub: take the task of `space` out of the pool for `machine`.
    pub(crate) async fn record_unpooled(&self, machine: &MemberId, space: &SpaceId) -> Result<()> {
        let (machine, space) = (machine.clone(), space.clone());
        (self.store)
            .write(move |tx| records::unpool(tx, &space, &machine))
            .await
    }

    /// As the hub: mark the task of `space` that `holder` holds withdrawn.
    pub(crate) async fn record_withdrawn(&self, holder: &MemberId, space: &SpaceId) -> Result<()> {
        let (holder, space) = (holder.clone(), space.clone());
        (self.store)
            .write(move |tx| records::withdraw(tx, &space, &holder))
            .await
    }

    /// As the hub: every pooled task.
    pub(crate) async fn local_pool_entries(&self) -> Result<Vec<PoolEntry>> {
        self.store.read(records::entries).await
    }
}

/// The unclaimed tasks of `entries` that `machine`, among `members`, may
/// claim: those not pinned to another machine whose profile it fits, which
/// `balanced` ranks it for among the connected machines, each with the
/// delay of its claim.
fn claimable(entries: Vec<PoolEntry>, members: &[Member], machine: &MemberId) -> Vec<Claimable> {
    let claimer_may = |entry: &PoolEntry| {
        entry.claim.is_none() && entry.task.pinned.as_ref().is_none_or(|pin| pin == machine)
    };
    (entries.into_iter().filter(claimer_may))
        .filter_map(|entry| {
            let origin = entry.task.request.origin.as_deref();
            let machines: Vec<Machine> = placed_machines(members.iter(), origin);
            let snapshot = Snapshot {
                request: entry.task.request.clone(),
                machines,
            };
            let delay = claim_delay(&Balanced.place(&snapshot), machine)?;
            Some(Claimable {
                task: entry.task,
                delay_seconds: delay.as_secs(),
            })
        })
        .collect()
}

/// The spaces of `entries` that `machine` claimed and has yet to start, or
/// holds unclaimed.
fn here(entries: Vec<PoolEntry>, machine: &MemberId) -> HashSet<SpaceId> {
    (entries.into_iter())
        .filter(|entry| match &entry.claim {
            Some(claim) => &claim.machine == machine && !entry.ended,
            None => &entry.holder == machine,
        })
        .map(|entry| entry.task.space)
        .collect()
}

fn delivered(reply: Reply) -> Result<()> {
    match reply {
        Reply::Delivered => Ok(()),
        reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
    }
}

#[cfg(test)]
mod tests;
