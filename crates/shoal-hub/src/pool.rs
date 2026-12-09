//! The hub's pool of starts that wait unplaced until a machine claims one,
//! as `docs/design/hub.md#the-pool` describes. The pool's record is such a
//! start's only record until its claimer records the space. Each machine
//! calls these operations, which go through the hub; the hub's own machine
//! answers them itself.
use std::{collections::HashSet, time::Duration};

use anyhow::{Context as _, Result, anyhow, ensure};
use shoal_ids::{
    member_ids::MemberId,
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    hub::{
        Member,
        directory::{Directory, Listed},
        link::{Call, Reply},
        pool::{BidOutcome, Claimable, PoolEntry, PooledTask},
        routing::{Told, Vouched},
    },
    placement::{
        Policy,
        snapshot::{Capacity, Machine, Snapshot},
    },
    protocol::{Body, Operation},
    space_names::SpaceSelector,
};
use shoal_schedule::placement::{
    Balanced, Placer,
    pool::{Bid, job_claim_delay},
};

use crate::{Hub, daemon::Daemon, log, placement::placed_machines, time::UnixTime};

mod assignees;
pub(crate) mod bids;
pub(crate) mod claims;
mod commands;
mod decide;
mod jobs;
pub(crate) mod offers;
mod records;
mod starting;
mod worker;

pub(crate) use claims::PoolClaimKind;
pub(crate) use jobs::labels::RunnerLabels;
pub(crate) use jobs::records::{GoneJobKind, PooledJobKind};
pub(crate) use records::{PoolKind, ReceiptKind, forget, granted_spaces, numbers};

/// Whether this machine's claim of the pooled start of `space` may remove
/// the space: one a crash cut off before its launch was queued, which a
/// recording run again replaces.
pub fn claimed_space_unsettled(state: &shoal_store::State, space: &SpaceId) -> bool {
    claims::step_of(state, space) == Some(claims::Step::Claimed)
}

/// Every claim of a pooled start this machine holds, from its bid until
/// the hub settles its grant.
pub fn pool_claims(state: &shoal_store::State) -> Vec<claims::Claimed> {
    claims::all(state)
}

impl Hub {
    /// Keep `task` in the hub's pool as the only record of its space, until
    /// a machine claims it, numbering a new space from this machine's
    /// spares, and return the number the hub keeps for the space, which no
    /// space here takes from then on. It fails while the hub cannot be
    /// asked.
    pub async fn pool_task(&self, daemon: &dyn Daemon, task: PooledTask) -> Result<SpaceNumber> {
        let space = task.space.clone();
        let number = self.send_task(daemon, task).await?;
        // Its caller fails the start rather than send it again.
        if let Err(error) = self.sent_task(daemon, &space).await {
            log!("hub: could not tell the hub this machine sends space {space} no more: {error:#}");
        }
        Ok(number)
    }

    /// Send `task` to the pool, numbered from this machine's spares where
    /// no machine numbered its space before, and return its number. A
    /// resend after a lost answer adds nothing while the pool keeps its
    /// receipt.
    async fn send_task(&self, daemon: &dyn Daemon, task: PooledTask) -> Result<SpaceNumber> {
        let number = self
            .send_to_pool(daemon, self.numbered(task).await?)
            .await?;
        (self.store)
            .write(move |tx| crate::numbering::spend(tx, number))
            .await?;
        Ok(number)
    }

    /// Tell the hub that this machine sends the task of `space` no more,
    /// which drops the pool's receipt of its sends.
    async fn sent_task(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_sent(&own, space).await;
        }
        let call = Call::Sent {
            space: space.clone(),
        };
        delivered(self.through_hub(call).await?)
    }

    /// `task` numbered from this machine's spares, unless a machine
    /// numbered its space before.
    async fn numbered(&self, mut task: PooledTask) -> Result<PooledTask> {
        if task.number != SpaceNumber::default() {
            return Ok(task);
        }
        let id = task.space.clone();
        let next = (self.store)
            .write(move |tx| crate::numbering::take_for_pool(tx, &id))
            .await?;
        task.number = next.unwrap_or(task.number);
        Ok(task)
    }

    async fn send_to_pool(&self, daemon: &dyn Daemon, task: PooledTask) -> Result<SpaceNumber> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_pooled(daemon, &own, task).await;
        }
        match self
            .through_hub(Call::Pool {
                task: Box::new(task),
            })
            .await?
        {
            Reply::Pooled(number) => Ok(number),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// The pooled CI jobs this machine may claim, each with how long it
    /// holds back its claim for the machines placement ranks ahead of it.
    async fn claimable(&self, daemon: &dyn Daemon) -> Result<Vec<Claimable>> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.claimable_for(daemon, &own).await;
        }
        match self.through_hub(Call::Claimable).await? {
            Reply::Claimable(claimable) => Ok(claimable),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// This machine's claim of the pooled CI job of `space`, which the hub
    /// grants it until it confirms it queued the job: the task, none once
    /// another machine claimed it or it left the pool.
    async fn claim_task(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<Option<PooledTask>> {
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

    /// Hold room in this machine's queue for the pooled task of `space` in
    /// `repository`, of `work`, which its admission picked, and have the
    /// pool's worker bid for it, saying whether this machine starts it only
    /// by displacing running work, as it `displaces`. Its caller holds the
    /// queue's gate, so the next admission counts the room.
    pub async fn hold_pooled(
        &self,
        (space, repository): (&SpaceId, Option<RepositoryId>),
        work: claims::Work,
        displaces: bool,
    ) -> Result<()> {
        let space = space.clone();
        (self.store)
            .write(move |tx| {
                claims::bid(tx, (&space, repository.as_ref()), work, displaces);
                Ok(())
            })
            .await?;
        self.offered.wake.notify_one();
        Ok(())
    }

    /// This machine's bid, of `capacity`, for the pooled start of `space`,
    /// which it starts only by displacing running work where it
    /// `displaces`: the start where the hub granted it to this machine, at
    /// once or once the bids' window closed.
    async fn bid(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        capacity: Capacity,
        displaces: bool,
    ) -> Result<BidOutcome> {
        if self.is_hub(daemon) {
            let bid = Bid {
                machine: self.own_member().await?,
                capacity,
                displaces,
                now: false,
            };
            return self.record_bid(daemon, space, bid).await;
        }
        let call = Call::Bid {
            space: space.clone(),
            capacity,
            displaces,
        };
        match self.through_hub(call).await? {
            Reply::Bid(outcome) => Ok(outcome),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// Tell the hub that this machine recorded the space of the task of
    /// `space` it was granted, which the hub then drops.
    async fn confirm_task(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        recorded: bool,
    ) -> Result<()> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.record_confirmed(daemon, &own, space, recorded).await;
        }
        let call = Call::Confirm {
            space: space.clone(),
            recorded,
        };
        delivered(self.through_hub(call).await?)
    }

    /// The tasks the hub granted this machine that it has yet to confirm.
    async fn grants(&self, daemon: &dyn Daemon) -> Result<Vec<PoolEntry>> {
        if self.is_hub(daemon) {
            let own = self.own_member().await?;
            return self.granted_to(&own).await;
        }
        match self.through_hub(Call::Grants).await? {
            Reply::Pool(entries) => Ok(entries),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// Every pooled task, granted or not; none on a machine in no hub.
    pub async fn pool_entries(&self, daemon: &dyn Daemon) -> Result<Vec<PoolEntry>> {
        if self.is_hub(daemon) {
            return self.local_pool_entries().await;
        }
        if self.this_machine(daemon).await?.is_none() {
            return Ok(Vec::new());
        }
        match self.through_hub(Call::PoolEntries).await? {
            Reply::Pool(entries) => Ok(entries),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

    /// The spaces of the pooled starts this machine claimed that it has yet
    /// to record whole, whose recording a crash may have cut off and which
    /// recovery records again from the hub's grant: no package or hand-over
    /// takes them, since that grant would start them here again. A claim it
    /// recorded is this machine's like any other space.
    pub(crate) async fn recording_here(&self) -> HashSet<SpaceId> {
        claims::recording(&self.store.state())
    }

    /// As the hub: keep `task`, which `sender` sends, in the pool, under
    /// the number the hub keeps for its space, which it returns, and settle
    /// the assignees of the issues it links. A task another machine claimed
    /// meanwhile stays as that machine was granted it.
    pub(crate) async fn record_pooled(
        &self,
        daemon: &dyn Daemon,
        sender: &MemberId,
        mut task: PooledTask,
    ) -> Result<SpaceNumber> {
        let sender = sender.clone();
        let now = UnixTime::now();
        let others = self.records.clone();
        let (number, settled) = (self.store)
            .write(move |tx| {
                task.number =
                    crate::directory::take_number_for_pool(tx, &sender, &task.space, task.number)?;
                let put = records::put(tx, &sender, &task, now)?;
                if put == records::Put::Kept {
                    others.links().pool_issues(tx, &task)?;
                }
                Ok((task.number, put.settles().then_some(task)))
            })
            .await?;
        self.pool_changed();
        self.settle_pooled(daemon, settled).await;
        Ok(number)
    }

    /// As the hub: the ungranted CI jobs `machine` may claim, which it can
    /// run and placement ranks it for, each with its claim's delay.
    pub(crate) async fn claimable_for(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
    ) -> Result<Vec<Claimable>> {
        let entries = self.local_pool_entries().await?;
        let members = self.local_hub_overview(daemon).await?.members;
        let policy = self.config.current().machine.hub.placement;
        Ok(claimable(entries, (&members, policy), machine))
    }

    /// As the hub: grant `machine` the CI job of `space`; none for a start,
    /// which goes by bids.
    pub(crate) async fn record_task_claim(
        &self,
        machine: &MemberId,
        space: &SpaceId,
    ) -> Result<Option<PooledTask>> {
        let entry = self.pool_entry(space).await?;
        if entry.is_none_or(|entry| entry.task.job().is_none()) {
            return Ok(None);
        }
        self.grant_pooled(space, machine).await
    }

    /// As the hub: drop the task of `space` granted to `machine`, which
    /// `recorded` its space or refused it, and hand its assignees over to
    /// that machine, or take them back.
    pub(crate) async fn record_confirmed(
        &self,
        daemon: &dyn Daemon,
        machine: &MemberId,
        space: &SpaceId,
        recorded: bool,
    ) -> Result<()> {
        let (machine, space) = (machine.clone(), space.clone());
        let others = self.records.clone();
        let left = (self.store)
            .write(move |tx| assignees::confirm(tx, others.links(), (&space, &machine), recorded))
            .await?;
        self.pool_changed();
        self.release_left(daemon, left).await;
        Ok(())
    }

    /// As the hub: drop the receipt of what `machine` sent of the task of
    /// `space`, which it sends no more.
    pub(crate) async fn record_sent(&self, machine: &MemberId, space: &SpaceId) -> Result<()> {
        let (machine, space) = (machine.clone(), space.clone());
        (self.store)
            .write(move |tx| {
                records::forget_receipt(tx, &space, &machine);
                Ok(())
            })
            .await
    }

    /// As the hub: the tasks granted to `machine` that it has yet to
    /// record.
    pub(crate) async fn granted_to(&self, machine: &MemberId) -> Result<Vec<PoolEntry>> {
        let state = self.store.state();
        Ok(jobs::unsettled(&state, records::granted(&state, machine)))
    }

    /// As the hub: every pooled task.
    pub(crate) async fn local_pool_entries(&self) -> Result<Vec<PoolEntry>> {
        Ok(records::entries(&self.store.state()))
    }

    /// As the hub: the pooled tasks whose space no machine has reported
    /// yet.
    async fn unrecorded_pool_entries(&self) -> Result<Vec<PoolEntry>> {
        Ok(records::unrecorded(&self.store.state()))
    }

    /// As the hub: its answer to `operation`, which the member `from` sent
    /// for the caller `caller` vouches for, for the space `space` names,
    /// where that space waits in the pool; none for any other space.
    /// `directory` decides whether the caller's scope reaches it.
    pub(crate) async fn answer_pooled(
        &self,
        daemon: &dyn Daemon,
        directory: &Directory,
        space: &SpaceSelector,
        (operation, caller): (&Operation, &Vouched),
        from: &Member,
    ) -> Result<Option<Body>> {
        let entries = self.unrecorded_pool_entries().await?;
        let pooled = |entry: &PoolEntry| space.selects(&entry.task.space, entry.task.number);
        let Some(entry) = entries.iter().find(|entry| pooled(entry)) else {
            return Ok(None);
        };
        if let Some(outside) = commands::ensure_reached(directory, entry, caller, space)? {
            return Ok(Some(outside));
        }
        let command = commands::command(operation, space, caller)?;
        if let commands::Command::StartNow { machine } = command {
            let named = (machine.as_ref()).map(|machine| (machine, from));
            let started = self.start_pooled_now(daemon, directory, entry, named);
            return started.await.map(Some);
        }
        let own = self.own_member().await?;
        let hub = (directory.machine(&own).cloned()).context("the hub lists its own machine")?;
        let space = entry.task.space.clone();
        let others = self.records.clone();
        let (answer, left) = (self.store)
            .write(move |tx| commands::answer(tx, (&hub, others.links()), &space, command))
            .await?;
        self.pool_changed();
        self.release_left(daemon, left).await;
        Ok(Some(answer))
    }

    /// As the hub: `told` addressed past the spaces that wait in the pool,
    /// which no machine runs to take it: to the nearest space above them a
    /// machine records, or to space 0. One that waits for a pooled space's
    /// own agent is refused, since that agent has yet to start.
    pub(crate) async fn past_pool(&self, told: Told) -> Result<Told> {
        let entries = self.unrecorded_pool_entries().await?;
        let above = decide::above_pool(&entries, &told.above).unwrap_or_else(SpaceId::root);
        if above == told.above {
            return Ok(told);
        }
        ensure!(
            !told.exact,
            "space {} waits in the hub's pool, and its agent has yet to start",
            told.above
        );
        Ok(Told { above, ..told })
    }

    /// As the hub: the pooled spaces as the directory lists them, under
    /// the hub's own machine, which keeps their only record.
    pub(crate) async fn listed_pooled(&self) -> Result<Vec<Listed>> {
        let own = self.own_member().await?;
        let entries = self.unrecorded_pool_entries().await?;
        Ok((entries.iter()).map(|entry| entry.listed(&own)).collect())
    }
}

/// The ungranted CI jobs of `entries` that `machine`, among `members`, may
/// claim under the hub's placement `policy`, each with the delay of its
/// claim. Under `local`, which keeps work where it is found, any machine
/// that found a job claims it at once. A start goes by bids instead.
fn claimable(
    entries: Vec<PoolEntry>,
    (members, policy): (&[Member], Policy),
    machine: &MemberId,
) -> Vec<Claimable> {
    let claimable = |entry: &PoolEntry| entry.grant.is_none() && entry.task.job().is_some();
    (entries.into_iter().filter(claimable))
        .map(|entry| {
            let origin = entry.task.request.origin.as_deref();
            let machines: Vec<Machine> = placed_machines(members.iter(), origin);
            let snapshot = Snapshot {
                request: entry.task.request.clone(),
                machines,
            };
            let delay = match policy {
                Policy::Local => Duration::ZERO,
                _ => job_claim_delay(&Balanced.place(&snapshot), machine),
            };
            Claimable {
                task: entry.task,
                delay_seconds: delay.as_secs(),
            }
        })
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
