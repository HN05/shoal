//! The pool's record is a start's only record until its claimer records the
//! space.
use std::collections::HashSet;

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
        pool::{BidOutcome, PoolEntry, PooledTask},
        routing::{Told, Vouched},
    },
    placement::snapshot::{Capacity, SeedDelay},
    protocol::Operation,
    space_names::SpaceSelector,
};
use shoal_schedule::placement::pool::Bid;
use shoal_store::State;

use crate::{Hub, daemon::Daemon, log, routing::Routed, time::UnixTime};

mod assignees;
pub(crate) mod bids;
pub(crate) mod claims;
mod commands;
mod decide;
pub(crate) mod imports;
mod jobs;
pub(crate) mod maybe_kept;
pub(crate) mod offers;
mod records;
mod starting;
mod worker;

pub(crate) use claims::PoolClaimKind;
pub(crate) use jobs::bounds::JobBoundKind;
pub(crate) use jobs::labels::RunnerLabels;
pub(crate) use jobs::records::{GoneJobKind, PooledJobKind};
pub(crate) use records::{
    PoolKind, ReceiptKind, drop_handover, forget, granted_spaces, keep_handover, numbers, pooled,
};

/// A recording run again replaces a space a crash cut off before its launch
/// was queued.
pub fn claimed_space_unsettled(state: &shoal_store::State, space: &SpaceId) -> bool {
    claims::start_unsettled(state, space)
}

pub fn pool_claims(state: &shoal_store::State) -> Vec<claims::Claimed> {
    claims::all(state)
}

/// Every change to the claims [`pool_claims`] returns.
pub fn claims_interest() -> shoal_store::watches::Interest {
    shoal_store::watches::Interest::all::<claims::PoolClaimKind>()
}

impl Hub {
    pub async fn pool_task(&self, daemon: &dyn Daemon, task: PooledTask) -> Result<SpaceNumber> {
        let space = task.space.clone();
        let number = self.send_task(daemon, task).await?;
        // Its caller fails the start rather than send it again.
        if let Err(error) = self.sent_task(daemon, &space).await {
            log!("hub: could not tell the hub this machine sends space {space} no more: {error:#}");
        }
        Ok(number)
    }

    /// A resend after a lost answer adds nothing while the pool keeps its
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

    /// The caller holds the
    /// queue's gate, so the next admission counts the room.
    pub async fn hold_pooled(
        &self,
        (space, repository): (&SpaceId, Option<RepositoryId>),
        blocker_revision: u64,
        work: claims::Work,
        displaces: bool,
    ) -> Result<()> {
        let space = space.clone();
        (self.store)
            .write(move |tx| {
                claims::bid(
                    tx,
                    (&space, repository.as_ref()),
                    blocker_revision,
                    work,
                    displaces,
                );
                Ok(())
            })
            .await?;
        self.offered.wake.notify_one();
        Ok(())
    }

    async fn bid(
        &self,
        daemon: &dyn Daemon,
        claimed: &claims::Claimed,
        (capacity, seed_delay): (Capacity, Option<SeedDelay>),
    ) -> Result<BidOutcome> {
        let space = &claimed.space;
        let blocker_revision = claimed.blocker_revision;
        let displaces = claimed.displaces;
        if self.is_hub(daemon) {
            let bid = Bid {
                machine: self.own_member().await?,
                capacity,
                displaces,
                seed_delay,
            };
            return self
                .record_bid(daemon, space, blocker_revision, (bid, None))
                .await;
        }
        let call = Call::Bid {
            blocker_revision,
            space: space.clone(),
            capacity,
            seed_delay,
            displaces,
        };
        match self.through_hub(call).await? {
            Reply::Bid(outcome) => Ok(outcome),
            reply => Err(anyhow!("the hub answered with an unexpected {reply:?}")),
        }
    }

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

    /// Recovery records these spaces again from the hub's grant, so no
    /// package or hand-over
    /// takes them, since that grant would start them here again. A claim it
    /// recorded is this machine's like any other space.
    pub(crate) async fn recording_here(&self) -> HashSet<SpaceId> {
        claims::recording(&self.store.state())
    }

    /// A task another machine claimed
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

    pub(crate) async fn record_sent(&self, machine: &MemberId, space: &SpaceId) -> Result<()> {
        let (machine, space) = (machine.clone(), space.clone());
        (self.store)
            .write(move |tx| {
                records::forget_receipt(tx, &space, &machine);
                Ok(())
            })
            .await
    }

    pub(crate) async fn granted_to(&self, machine: &MemberId) -> Result<Vec<PoolEntry>> {
        let state = self.store.state();
        Ok(jobs::unsettled(&state, records::granted(&state, machine)))
    }

    pub(crate) async fn local_pool_entries(&self) -> Result<Vec<PoolEntry>> {
        Ok(records::entries(&self.store.state()))
    }

    async fn unrecorded_pool_entries(&self) -> Result<Vec<PoolEntry>> {
        Ok(records::unrecorded(&self.store.state()))
    }

    pub(crate) async fn answer_pooled(
        &self,
        daemon: &dyn Daemon,
        directory: &Directory,
        space: &SpaceSelector,
        (operation, caller): (&Operation, &Vouched),
        from: &Member,
    ) -> Result<Option<Routed>> {
        let entries = self.unrecorded_pool_entries().await?;
        let pooled = |entry: &PoolEntry| space.selects(&entry.task.space, entry.task.number);
        let Some(entry) = entries.iter().find(|entry| pooled(entry)) else {
            return Ok(None);
        };
        if let Some(outside) = commands::ensure_reached(directory, entry, caller, space)? {
            return Ok(Some(Routed::Answered(Box::new(outside))));
        }
        let command = commands::command(operation, space, caller)?;
        if let Some(context) = commands::blocker_repository(&entry.task, &command)? {
            return Ok(Some(context));
        }
        if let commands::Command::StartNow { machine } = command {
            let named = (machine.as_ref()).map(|machine| (machine, from));
            let started = self.start_pooled_now(daemon, directory, entry, named);
            return Ok(Some(Routed::Answered(Box::new(started.await?))));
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
        Ok(Some(Routed::Answered(Box::new(answer))))
    }

    /// A message that waits for a pooled space's
    /// own agent is refused, since that agent has yet to start.
    pub(crate) async fn past_pool(&self, told: Told) -> Result<Told> {
        let entries = self.unrecorded_pool_entries().await?;
        let above = decide::above_pool(&entries, &told.above);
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
}

pub(crate) fn above_unrecorded(state: &State, above: &SpaceId) -> SpaceId {
    decide::above_pool(&records::unrecorded(state), above)
}

pub(crate) fn listed_pooled(state: &State, own: &MemberId) -> Vec<Listed> {
    (records::unrecorded(state).iter())
        .map(|entry| entry.listed(own))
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
