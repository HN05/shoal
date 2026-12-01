//! The loop every machine of a hub runs over the pool: it tends the pooled
//! tasks it holds or claimed, and claims the next one its queue has room
//! for.
use std::{collections::HashMap, sync::Arc};

use anyhow::{Context as _, Result};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    hub::{
        pool::{PoolEntry, PooledTask, PooledWork},
        routing::Forwarded,
    },
    launches::PooledRole,
    protocol::{LaunchMethod, Method, Operation},
};
use tokio::time::Instant;

use super::tending::{self, LOOK_EVERY, Tending};
use crate::{
    Hub,
    daemon::{Daemon, PooledStart},
    log,
    time::UnixTime,
};

/// When this machine first could claim each task it may claim now, which
/// its claim's delay counts from. A restart forgets them, so it claims at
/// once, as a job's claim does.
type Seen = HashMap<SpaceId, Instant>;

impl Hub {
    /// Tend the pool until the daemon stops, while this machine is the hub
    /// or a member of one.
    pub(crate) async fn keep_tending_pool(&self, daemon: &Arc<dyn Daemon>) {
        let mut seen = Seen::new();
        let mut failing = None;
        loop {
            match self.tend_pool(daemon, &mut seen).await {
                Ok(()) => failing = None,
                Err(error) => {
                    // A hub that stays out of reach is logged once.
                    let message = format!("{error:#}");
                    if failing.as_ref() != Some(&message) {
                        log!("hub: could not tend the pool: {message}");
                    }
                    failing = Some(message);
                }
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    /// Tend each pooled task this machine holds or claimed, then claim the
    /// next one its queue has room for.
    async fn tend_pool(&self, daemon: &Arc<dyn Daemon>, seen: &mut Seen) -> Result<()> {
        let Some(this) = self.this_machine(&**daemon).await? else {
            seen.clear();
            return Ok(());
        };
        let room = daemon.queue().queue_room().await?;
        let entries = self.pool_entries(&**daemon).await?;
        for entry in &entries {
            self.tend_entry(daemon, &this.id, entry, tending::admits(&room))
                .await;
        }
        self.start_unlisted(&**daemon, &entries).await?;
        if !tending::has_room(&room) {
            seen.clear();
            return Ok(());
        }
        self.claim_next(daemon, &this.id, seen).await
    }

    /// Do what `me`, which `admits` new work or not, does about `entry`, by
    /// where its start stands here.
    async fn tend_entry(
        &self,
        daemon: &Arc<dyn Daemon>,
        me: &MemberId,
        entry: &PoolEntry,
        admits: bool,
    ) {
        let space = &entry.task.space;
        let tended = async {
            let here = daemon.queue().pooled_start(space).await?;
            let priority = match here {
                Some(_) => daemon.spaces().priority_set_on(space).await?,
                None => None,
            };
            let tending = tending::tend(entry, me, (here, priority), admits);
            self.apply_tending(daemon, entry, tending).await
        };
        if let Err(error) = tended.await {
            log!("hub: could not tend the pooled start of space {space}: {error:#}");
        }
    }

    /// Let each launch here that waits for a claim of a start the pool's
    /// `entries` have long not listed go on here, as a start the hub never
    /// kept, or forgot, does.
    async fn start_unlisted(&self, daemon: &dyn Daemon, entries: &[PoolEntry]) -> Result<()> {
        let placeholders = daemon.queue().placeholders().await?;
        for space in tending::unlisted(&placeholders, entries, UnixTime::now()) {
            log!("hub: the pool does not list the start of space {space}, so it goes on here");
            daemon.queue().release_placement(&space, false).await?;
        }
        Ok(())
    }

    /// Claim the task this machine, `me`, may claim now, if any, once its
    /// delay counted from when `seen` first saw it passed.
    async fn claim_next(
        &self,
        daemon: &Arc<dyn Daemon>,
        me: &MemberId,
        seen: &mut Seen,
    ) -> Result<()> {
        let claimable = self.claimable(&**daemon).await?;
        let now = Instant::now();
        seen.retain(|space, _| claimable.iter().any(|c| &c.task.space == space));
        for claimable in &claimable {
            seen.entry(claimable.task.space.clone()).or_insert(now);
        }
        let Some(next) = tending::next_claim(&claimable, seen, now) else {
            return Ok(());
        };
        let space = next.task.space.clone();
        seen.remove(&space);
        self.claim_and_start(daemon, me, &space).await
    }

    /// Do what `tending` says about `entry`.
    async fn apply_tending(
        &self,
        daemon: &Arc<dyn Daemon>,
        entry: &PoolEntry,
        tending: Tending,
    ) -> Result<()> {
        let space = &entry.task.space;
        match tending {
            Tending::Unpool => self.unpool(&**daemon, space).await,
            Tending::Unclaim => self.give_back(daemon, &entry.task).await,
            Tending::Retire => self.retire_waiting(&**daemon, space).await,
            Tending::Rewait => self.wait_again(daemon, &entry.task).await,
            Tending::Withdraw => self.withdraw(&**daemon, space).await,
            Tending::End => {
                self.retire_waiting(&**daemon, space).await?;
                self.unpool(&**daemon, space).await
            }
            Tending::Reprioritize(priority) => {
                let task = entry.task.clone().at_priority(priority);
                self.pool_task(&**daemon, task).await
            }
            Tending::Nothing => Ok(()),
        }
    }

    /// Claim the pooled task of `space` for this machine, `me`, and start
    /// it: the launch this machine holds waiting goes, and another's runs
    /// here. A start that fails here goes back to the pool.
    async fn claim_and_start(
        &self,
        daemon: &Arc<dyn Daemon>,
        me: &MemberId,
        space: &SpaceId,
    ) -> Result<()> {
        let Some(task) = self.claim_task(&**daemon, space).await? else {
            return Ok(());
        };
        log!("hub: machine {me} claimed the pooled start of space {space}");
        let started = match daemon.queue().pooled_start(space).await? {
            Some(PooledStart::Waits) => daemon.queue().release_placement(space, true).await,
            _ => self.run_pooled(daemon, task, PooledRole::Claimed).await,
        };
        if let Err(error) = started {
            log!("hub: the claimed start of space {space} did not start here: {error:#}");
            self.unclaim_task(&**daemon, space).await?;
        }
        Ok(())
    }

    /// Return the claimed `task` to the pool, as this machine admits no new
    /// work, holding it waiting until another machine claims it.
    async fn give_back(&self, daemon: &Arc<dyn Daemon>, task: &PooledTask) -> Result<()> {
        self.wait_again(daemon, task).await?;
        log!(
            "hub: returned the pooled start of space {} to the pool",
            task.space
        );
        self.unclaim_task(&**daemon, &task.space).await
    }

    /// Remove what this machine made of `task`, and record it waiting
    /// again, so the space stays listed with its number until a machine
    /// claims it.
    async fn wait_again(&self, daemon: &Arc<dyn Daemon>, task: &PooledTask) -> Result<()> {
        let space = &task.space;
        self.retire_waiting(&**daemon, space).await?;
        if let Err(error) = self
            .run_pooled(daemon, task.clone(), PooledRole::Waits)
            .await
        {
            log!("hub: could not record the returned start of space {space} again: {error:#}");
        }
        Ok(())
    }

    /// Remove this machine's record of the pooled start of `space`, whose
    /// start another machine runs, or which this one gives back.
    async fn retire_waiting(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        let Some(found) = daemon.spaces().find_space(space).await? else {
            return Ok(());
        };
        daemon.packages().retire_pooled(&found).await
    }

    /// Run the start of `task` here as its caller's, in `role`.
    async fn run_pooled(
        &self,
        daemon: &Arc<dyn Daemon>,
        task: PooledTask,
        role: PooledRole,
    ) -> Result<()> {
        let PooledWork::Start { mut launch, caller } = task.work;
        let pooled = launch
            .pooled
            .as_mut()
            .context("a pooled start names its space")?;
        pooled.role = role;
        let method = Method::Operation(Operation::Launch(LaunchMethod::Launch { launch }));
        let request = Forwarded {
            caller,
            method: serde_json::to_value(method)?,
            summary: format!("the pooled start of space {}", task.space),
            space: Some(task.space.clone()),
            unheard: true,
        };
        let answered = self.serve_forwarded(&**daemon, request).await?;
        crate::forwarding::answered_body(answered.frames).map(drop)
    }
}
