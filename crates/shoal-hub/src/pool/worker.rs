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

use super::{
    steps::Step,
    tending::{self, Here, LOOK_EVERY, Tending},
};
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
        let _turn = self.pool_turn.lock().await;
        // Its claims wait for the hub to return them, and it claims none.
        if self.going_dark() {
            seen.clear();
            return Ok(());
        }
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
        self.forget_unlisted_steps(&entries).await?;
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
            let here = self.here(&**daemon, space).await?;
            let tending = tending::tend(entry, me, here, admits);
            self.apply_tending(daemon, entry, (tending, here)).await
        };
        if let Err(error) = tended.await {
            log!("hub: could not tend the pooled start of space {space}: {error:#}");
        }
    }

    /// Settle this machine's claims before it announces that it goes dark,
    /// after which the hub returns those it has not marked ended. It holds
    /// the launch of each its queue has yet to admit for a claim again, so
    /// the queue starts none that another machine may claim meanwhile, and
    /// marks ended each its queue admitted, so the hub keeps it here.
    pub(crate) async fn settle_claims_before_dark(&self, daemon: &dyn Daemon) {
        let _turn = self.pool_turn.lock().await;
        let settled = async {
            let Some(this) = self.this_machine(daemon).await? else {
                return anyhow::Ok(());
            };
            for entry in self.pool_entries(daemon).await? {
                let space = &entry.task.space;
                let mine = (entry.claim.as_ref()).is_some_and(|claim| claim.machine == this.id);
                if !mine || entry.ended {
                    continue;
                }
                let admitted = match daemon.queue().pooled_start(space).await? {
                    Some(PooledStart::Started) => true,
                    Some(_) => !daemon.queue().hold_placement(space).await?,
                    None => false,
                };
                if admitted {
                    self.unpool(daemon, space).await?;
                }
            }
            Ok(())
        };
        if let Err(error) = settled.await {
            log!("hub: could not settle this machine's pooled claims before going dark: {error:#}");
        }
    }

    /// What this machine knows of the pooled start of `space`.
    async fn here(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<Here> {
        let start = daemon.queue().pooled_start(space).await?;
        let priority = match start {
            Some(_) => daemon.spaces().priority_set_on(space).await?,
            None => None,
        };
        let step = self.step_of(space).await?;
        Ok(Here {
            start,
            priority,
            step,
        })
    }

    /// Let each launch here that waits for a claim of a start the pool's
    /// `entries` have long not listed go on here, as a start the hub never
    /// kept, or forgot, does; one another machine runs, as one claimed
    /// while this machine was away, goes from here instead.
    async fn start_unlisted(&self, daemon: &dyn Daemon, entries: &[PoolEntry]) -> Result<()> {
        let placeholders = daemon.queue().placeholders().await?;
        for space in tending::unlisted(&placeholders, entries, UnixTime::now()) {
            if self.owner_elsewhere(daemon, &space).await?.is_some() {
                log!("hub: another machine runs the start of space {space}, so its copy here goes");
                self.retire_waiting(daemon, &space).await?;
                continue;
            }
            log!("hub: the pool does not list the start of space {space}, so it goes on here");
            daemon.queue().release_placement(&space).await?;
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
        let mut claimable = self.claimable(&**daemon).await?;
        // A claim admits its start, so it keeps to the repository's limit.
        let mut fits = Vec::new();
        for task in &claimable {
            let origin = task.task.request.origin.as_deref();
            fits.push(daemon.queue().repository_has_room(origin).await?);
        }
        let mut fit = fits.into_iter();
        claimable.retain(|_| fit.next().unwrap_or(false));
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

    /// Do what `tending` says about `entry`, given what this machine knew
    /// of its start, recording each step before its effect.
    async fn apply_tending(
        &self,
        daemon: &Arc<dyn Daemon>,
        entry: &PoolEntry,
        (tending, here): (Tending, Here),
    ) -> Result<()> {
        let space = &entry.task.space;
        match tending {
            Tending::Unpool => {
                self.unpool(&**daemon, space).await?;
                self.forget_step(space).await
            }
            Tending::Release => {
                daemon.queue().release_placement(space).await?;
                self.set_step(space, Step::Claimed).await
            }
            Tending::Resume => self.start_claimed(daemon, &entry.task).await,
            Tending::Recorded => self.set_step(space, Step::Claimed).await,
            Tending::Return => {
                self.wait_again(daemon, &entry.task, here.start).await?;
                log!("hub: returned the pooled start of space {space} to the pool");
                self.unclaim_task(&**daemon, space).await?;
                self.forget_step(space).await
            }
            Tending::Rewait => {
                self.wait_again(daemon, &entry.task, here.start).await?;
                self.forget_step(space).await
            }
            Tending::Retire => {
                self.set_step(space, Step::Retired).await?;
                self.retire_waiting(&**daemon, space).await
            }
            Tending::Withdraw => self.withdraw(&**daemon, space).await,
            Tending::End => {
                self.retire_waiting(&**daemon, space).await?;
                self.unpool(&**daemon, space).await?;
                self.forget_step(space).await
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
    /// here. The claim's step comes first, so a lost answer or a crash
    /// resumes it.
    async fn claim_and_start(
        &self,
        daemon: &Arc<dyn Daemon>,
        me: &MemberId,
        space: &SpaceId,
    ) -> Result<()> {
        self.set_step(space, Step::Claiming).await?;
        let Some(task) = self.claim_task(&**daemon, space).await? else {
            return self.forget_step(space).await;
        };
        log!("hub: machine {me} claimed the pooled start of space {space}");
        match daemon.queue().pooled_start(space).await? {
            Some(PooledStart::Waits) => {
                daemon.queue().release_placement(space).await?;
                self.set_step(space, Step::Claimed).await
            }
            _ => self.start_claimed(daemon, &task).await,
        }
    }

    /// Run the start of `task`, which this machine claimed, here; a start
    /// that fails stays claimed, and the next look runs it again.
    async fn start_claimed(&self, daemon: &Arc<dyn Daemon>, task: &PooledTask) -> Result<()> {
        self.run_pooled(daemon, task.clone(), PooledRole::Claimed)
            .await?;
        self.set_step(&task.space, Step::Claimed).await
    }

    /// Remove what this machine made of `task`, whose start stands here as
    /// `start`, and record it waiting again, so the space stays listed with
    /// its number until a machine claims it. A failure leaves the step for
    /// the next look to resume.
    async fn wait_again(
        &self,
        daemon: &Arc<dyn Daemon>,
        task: &PooledTask,
        start: Option<PooledStart>,
    ) -> Result<()> {
        let space = &task.space;
        self.set_step(space, Step::Returning).await?;
        if start == Some(PooledStart::Waits) {
            return Ok(());
        }
        self.retire_waiting(&**daemon, space).await?;
        self.run_pooled(daemon, task.clone(), PooledRole::Waits)
            .await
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
