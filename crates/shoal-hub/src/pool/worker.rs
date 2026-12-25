use shoal_selectors::Selector;
use std::{collections::HashMap, sync::Arc};

use anyhow::{Context as _, Result};
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        pool::{BidOutcome, CarriedLogin, PooledTask, PooledWork},
        routing::{Forwarded, Told, ToldAbout, ToldRecord},
    },
    launches::PooledSpace,
    model::Space,
    protocol::{LaunchMethod, Method, Operation},
    state::WorkspaceState,
};

use super::{
    claims::{self, Claimed, Step, Work},
    decide::{
        self, AfterBid, Arrival, Grants, Heard, LOOK_EVERY, Record, RecordJob, Settle,
        SettleHandover, SettleJob,
    },
};
use crate::{Hub, daemon::Daemon, log};

impl Hub {
    pub(crate) async fn keep_tending_pool(&self, daemon: &Arc<dyn Daemon>) {
        let found = claims::bidding(&self.store.state()).into_iter();
        self.maybe_kept
            .found(found.map(|claimed| claimed.space))
            .await;
        let mut failing = None;
        loop {
            match self.tend_pool(&**daemon).await {
                Ok(()) => failing = None,
                Err(error) => {
                    // Admission bids for no offer it could not read again.
                    self.keep_offers(&**daemon, Vec::new());
                    // A hub that stays out of reach is logged once.
                    let message = format!("{error:#}");
                    if failing.as_ref() != Some(&message) {
                        log!("hub: could not tend the pool: {message}");
                    }
                    failing = Some(message);
                }
            }
            tokio::select! {
                () = tokio::time::sleep(LOOK_EVERY) => {}
                () = self.offered.wake.notified() => {}
            }
        }
    }

    async fn tend_pool(&self, daemon: &dyn Daemon) -> Result<()> {
        let _turn = self.pool_turn.lock().await;
        // A machine that goes dark takes nothing new; its hand-over carries
        // the starts it claimed, and it gives back the jobs that wait here.
        if self.going_dark() {
            self.keep_offers(daemon, Vec::new());
            return self.settle_jobs(daemon, &Grants::default(), true).await;
        }
        if self.this_machine(daemon).await?.is_none() {
            self.keep_offers(daemon, Vec::new());
            return self.drop_claims_without_hub(daemon).await;
        }
        // First, so a bid the hub cannot hear frees its slot while the hub
        // stays out of reach.
        self.settle_bids(daemon).await?;
        let room = daemon.queue().queue_room().await?;
        let held = (self.grants(daemon).await?.into_iter())
            .map(|entry| (entry.task.space, entry.task.assignees))
            .collect();
        let grants = Grants(held);
        self.settle_claims(daemon, &grants).await?;
        self.settle_jobs(daemon, &grants, !decide::admits(&room))
            .await?;
        // Read again: settling confirmed some, which must not run again.
        self.record_granted_tasks(daemon).await?;
        self.refresh_offers(daemon).await
    }

    pub(crate) async fn record_grants(
        &self,
        daemon: &dyn Daemon,
        start_job: Option<&SpaceId>,
    ) -> Result<()> {
        let mut failed = {
            let _turn = self.pool_turn.lock().await;
            self.record_granted_tasks(daemon).await?
        };
        let Some(space) = start_job else {
            return Ok(());
        };
        if let Some(error) = failed.remove(space) {
            return Err(error);
        }
        // Past the pool's turn, which admission's gate must not wait for.
        self.start_job_now(daemon, space).await
    }

    async fn record_granted_tasks(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<HashMap<SpaceId, anyhow::Error>> {
        let mut failed = HashMap::new();
        for granted in self.grants(daemon).await? {
            if let Err(error) = self.record_granted(daemon, &granted.task).await {
                let space = granted.task.space;
                log!("hub: could not record the pooled task of space {space}: {error:#}");
                failed.insert(space, error);
            }
        }
        Ok(failed)
    }

    async fn settle_bids(&self, daemon: &dyn Daemon) -> Result<()> {
        let bidding = claims::bidding(&self.store.state());
        let spaces = bidding.iter().map(|claimed| claimed.space.clone());
        self.maybe_kept.keep_only(&spaces.collect()).await;
        if bidding.is_empty() {
            return Ok(());
        }
        let capacity = daemon.queue().queue_room().await?;
        let bids = (bidding.iter()).map(|claimed| {
            let seed_delay = (claimed.repository.as_ref())
                .and_then(|repository| self.seed_delay(daemon, repository));
            self.bid(daemon, claimed, (capacity.clone(), seed_delay))
        });
        let outcomes = futures_util::future::join_all(bids).await;
        for (space, outcome) in (bidding.iter().map(|claimed| &claimed.space)).zip(outcomes) {
            let settled = self.settle_bid(daemon, space, outcome).await;
            if let Err(error) = settled {
                log!(
                    "hub: could not settle the bid for the pooled start of space {space}: {error:#}"
                );
            }
        }
        Ok(())
    }

    async fn settle_bid(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        outcome: Result<BidOutcome>,
    ) -> Result<()> {
        let heard = heard_of(space, outcome);
        let may_keep = self.maybe_kept.note(space, decide::keeps(&heard)).await;
        match decide::after_bid(heard, may_keep) {
            AfterBid::Record(task) => {
                log!("hub: this machine won the pooled start of space {space}");
                self.record_granted(daemon, &task).await
            }
            AfterBid::Drop => self.drop_bid(daemon, space).await,
            AfterBid::Keep => Ok(()),
        }
    }

    async fn drop_claims_without_hub(&self, daemon: &dyn Daemon) -> Result<()> {
        self.withdraw_own_bids().await;
        let dropped = (self.store)
            .write(|tx| Ok(claims::forget_without_hub(tx)))
            .await?;
        self.maybe_kept.forget_all().await;
        if dropped {
            daemon.queue().wake_admission();
        }
        Ok(())
    }

    async fn drop_bid(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        let dropped = space.clone();
        (self.store)
            .write(move |tx| {
                if claims::step_of(&tx.state(), &dropped) == Some(Step::Bidding) {
                    claims::forget(tx, &dropped);
                }
                Ok(())
            })
            .await?;
        self.maybe_kept.forget(space).await;
        daemon.queue().wake_admission();
        Ok(())
    }

    async fn settle_claims(&self, daemon: &dyn Daemon, grants: &Grants) -> Result<()> {
        for claimed in claims::all(&self.store.state()) {
            match claimed.work {
                Work::Start | Work::LightStart => {}
                Work::Handover => {
                    if let Err(error) = self.settle_handover(daemon, &claimed, grants).await {
                        let space = &claimed.space;
                        log!(
                            "hub: could not settle the claim of space {space} handed over: {error:#}"
                        );
                    }
                    continue;
                }
                // A job's claim settles as `settle_jobs` decides.
                Work::Job { .. } => continue,
            }
            let space = claimed.space.clone();
            let settled = async {
                let start = daemon.queue().pooled_start(&space).await?;
                let settle = decide::settle(claimed.step, start);
                self.apply_settle(daemon, claimed, settle, grants).await
            };
            if let Err(error) = settled.await {
                log!("hub: could not settle the pooled claim of space {space}: {error:#}");
            }
        }
        Ok(())
    }

    /// Settle this machine's claim of a space handed over once the hub no
    /// longer `grants` it and no import here has yet to queue its agents:
    /// start the space's waiting agents in its slot where the space is
    /// here, then forget the claim, which frees the slot.
    async fn settle_handover(
        &self,
        daemon: &dyn Daemon,
        claimed: &Claimed,
        grants: &Grants,
    ) -> Result<()> {
        let space = &claimed.space;
        let importing = self.imports.runs(space);
        let arrival = arrival(daemon.spaces().find_space(space).await?.as_ref());
        let granted = grants.hold(space);
        match decide::settle_handover(claimed.step, granted, (importing, arrival)) {
            SettleHandover::Keep => Ok(()),
            SettleHandover::Start => self.start_won_here(daemon, space).await,
            SettleHandover::Forget => {
                self.forget_claim(space).await?;
                daemon.queue().wake_admission();
                Ok(())
            }
        }
    }

    async fn apply_settle(
        &self,
        daemon: &dyn Daemon,
        claimed: Claimed,
        settle: Settle,
        grants: &Grants,
    ) -> Result<()> {
        match settle {
            Settle::Keep => Ok(()),
            // The claim keeps its space from changes until the grant runs the
            // start again, which records the space anew.
            Settle::Forget if grants.hold(&claimed.space) => Ok(()),
            Settle::Forget => self.forget_claim(&claimed.space).await,
            Settle::Settled { recorded } => {
                let carried = grants.carried(&claimed.space);
                self.settle_forgotten(daemon, (&claimed.space, carried), recorded)
                    .await
            }
        }
    }

    async fn kept_here(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<bool> {
        let found = daemon.spaces().find_space(space).await?;
        let done = found.is_some_and(|found| found.completion.is_some());
        Ok(done
            || daemon.spaces().user_holds(space).await?
            || self.has_children(daemon, space).await?)
    }

    async fn has_children(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<bool> {
        let within = daemon.spaces().spaces_within(Some(space)).await?;
        if within.iter().any(|below| &below.id != space) {
            return Ok(true);
        }
        let Some((_, directory)) = self.directory_or_known(daemon).await? else {
            return Ok(false);
        };
        let mut spaces = directory.tree_spaces();
        Ok(spaces.any(|listed| &listed.space.parent == space))
    }

    pub(crate) async fn give_back_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        let _turn = self.pool_turn.lock().await;
        self.settle_jobs(daemon, &Grants::default(), true).await
    }

    /// A job admission took meanwhile stays.
    pub async fn give_back_job(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<bool> {
        let _turn = self.pool_turn.lock().await;
        self.give_back(daemon, space).await
    }

    async fn settle_jobs(&self, daemon: &dyn Daemon, grants: &Grants, dark: bool) -> Result<()> {
        let claimed = (claims::all(&self.store.state()).into_iter())
            .filter(|claimed| matches!(claimed.work, Work::Job { .. }));
        for claimed in claimed {
            let space = claimed.space;
            let settled = async {
                let job = daemon.pooled_jobs().claimed_job(&space).await?;
                let granted = grants.hold(&space);
                let settle = decide::settle_job(claimed.step, job, granted, dark);
                self.apply_settle_job(daemon, &space, settle).await
            };
            if let Err(error) = settled.await {
                log!("hub: could not settle the claimed job of space {space}: {error:#}");
            }
        }
        Ok(())
    }

    async fn apply_settle_job(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        settle: SettleJob,
    ) -> Result<()> {
        match settle {
            SettleJob::Keep => Ok(()),
            SettleJob::Forget => self.forget_claim(space).await,
            SettleJob::GiveBack => self.give_back(daemon, space).await.map(drop),
            SettleJob::Release => self.release_job(daemon, space).await,
        }
    }

    /// Taken out of the queue first,
    /// so neither machine starts it while the pool hands it to another.
    async fn give_back(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<bool> {
        if !daemon.pooled_jobs().drop_claimed_job(space).await? {
            return Ok(false);
        }
        log!("hub: this machine gives the claimed job of space {space} back to the pool");
        self.release_job(daemon, space).await.map(|()| true)
    }

    async fn release_job(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        self.unclaim_job(daemon, space).await?;
        self.forget_claim(space).await
    }

    /// Records the claim first, then the job.
    async fn record_granted_job(&self, daemon: &dyn Daemon, task: &PooledTask) -> Result<()> {
        let space = &task.space;
        self.claim_step(task).await?;
        let jobs = daemon.pooled_jobs();
        let here = jobs.claimed_job(space).await?;
        let queued = match decide::record_job(here, runs_granted_job(daemon, task).await?) {
            RecordJob::Queue => (jobs.queue_claimed_job(task).await.map(drop))
                .with_context(|| format!("queueing the claimed job of space {space}")),
            RecordJob::GiveBack => Err(anyhow::anyhow!(
                "this machine's runner does not run the job of space {space}: it lacks the repository, its runner or the job's labels, or passed the job over"
            )),
            RecordJob::Confirm => Ok(()),
        };
        if let Err(error) = queued {
            self.confirm_task(daemon, space, false).await?;
            self.forget_claim(space).await?;
            return Err(error);
        }
        self.set_claim_step(task, Step::Recorded).await?;
        self.confirm_task(daemon, space, true).await
    }

    /// Records the claim first, then the space. A start cut off between its space and its launch
    /// goes and is recorded again, unless something keeps it.
    pub(super) async fn record_granted(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
    ) -> Result<()> {
        if task.job().is_some() {
            return self.record_granted_job(daemon, task).await;
        }
        // The hub continues a space handed over here, which imports it.
        if task.handover().is_some() {
            return self.claim_step(task).await.map(drop);
        }
        let space = &task.space;
        let step = self.claim_step(task).await?;
        match decide::record(step, daemon.queue().pooled_start(space).await?) {
            // A run a crash cut off after it queued the launch records it
            // now, so a cancel of that launch here stands.
            Record::Recorded if step == Step::Claimed => {
                self.set_claim_step(task, Step::Recorded).await?;
            }
            Record::Recorded => {}
            // Kept from a removal that took it, it stays without its launch,
            // which the space above hears how to start.
            Record::Again if self.kept_here(daemon, space).await? => {
                return self.keep_cut_off(daemon, task).await;
            }
            Record::Again => {
                daemon.packages().discard_cut_off_pooled(space).await?;
                return self.start_granted(daemon, task).await;
            }
            Record::Run => return self.start_granted(daemon, task).await,
        }
        self.take_on_assignees(daemon, space, &task.assignees)
            .await?;
        self.confirm_task(daemon, space, true).await
    }

    async fn start_granted(&self, daemon: &dyn Daemon, task: &PooledTask) -> Result<()> {
        match self.run_claimed(daemon, task.clone()).await? {
            Ran::Started => {
                self.set_claim_step(task, Step::Recorded).await?;
                (self.take_on_assignees(daemon, &task.space, &task.assignees)).await?;
                self.confirm_task(daemon, &task.space, true).await
            }
            Ran::Refused(error) => self.give_up_grant(daemon, task, &error).await,
        }
    }

    async fn give_up_grant(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
        error: &anyhow::Error,
    ) -> Result<()> {
        let space = &task.space;
        log!("hub: the pooled start of space {space} this machine won failed: {error:#}");
        self.tell_start_failed(daemon, task, error).await?;
        self.confirm_task(daemon, &task.space, false).await?;
        self.forget_claim(&task.space).await
    }

    async fn tell_start_failed(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
        error: &anyhow::Error,
    ) -> Result<()> {
        let message = format!(
            "The pooled start of space {} {} could not start on the machine that claimed it, so it left the hub's pool: {error:#}",
            Selector::from(task.number),
            task.name
        );
        self.tell_above(daemon, task, message).await
    }

    /// Confirms the grant so it never runs the start again.
    async fn keep_cut_off(&self, daemon: &dyn Daemon, task: &PooledTask) -> Result<()> {
        let message = decide::kept_notice(task.number, &task.name);
        self.tell_above(daemon, task, message).await?;
        self.settle_forgotten(daemon, (&task.space, &task.assignees), true)
            .await
    }

    async fn tell_above(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
        message: String,
    ) -> Result<()> {
        let told = Told {
            above: task.parent.clone(),
            about: Some(ToldAbout {
                space: task.space.clone(),
                name: task.name.clone(),
            }),
            for_user: true,
            exact: false,
            past_acting: false,
            record: ToldRecord::Alert {
                kind: AlertKind::StartFailed,
                message,
                files: Vec::new(),
                wakes: AlertKind::StartFailed.wakes(),
            },
            delivery: DeliveryId::generate(),
        };
        self.send_told(daemon, told).await
    }

    async fn claim_step(&self, task: &PooledTask) -> Result<Step> {
        let granted = task.clone();
        (self.store)
            .write(move |tx| Ok(claims::grant(tx, &granted)))
            .await
    }

    pub(super) async fn claimed_spaces(&self) -> Result<Vec<SpaceId>> {
        Ok((claims::all(&self.store.state()).into_iter())
            .map(|claimed| claimed.space)
            .collect())
    }

    async fn set_claim_step(&self, task: &PooledTask, step: Step) -> Result<()> {
        let task = task.clone();
        (self.store)
            .write(move |tx| {
                claims::set(tx, &task.space, step);
                Ok(())
            })
            .await
    }

    /// A grant still outstanding would find no claim here and run its start
    /// again, undoing a cancel.
    async fn settle_forgotten(
        &self,
        daemon: &dyn Daemon,
        (space, carried): (&SpaceId, &[CarriedLogin]),
        recorded: bool,
    ) -> Result<()> {
        // Read again as it goes: a confirmation that keeps a number for a
        // space a removal took since would keep it for no space.
        let recorded = recorded && daemon.spaces().find_space(space).await?.is_some();
        if recorded {
            self.take_on_assignees(daemon, space, carried).await?;
        }
        self.confirm_task(daemon, space, recorded).await?;
        self.forget_claim(space).await
    }

    async fn forget_claim(&self, space: &SpaceId) -> Result<()> {
        let forgotten = space.clone();
        (self.store)
            .write(move |tx| {
                claims::forget(tx, &forgotten);
                Ok(())
            })
            .await?;
        self.maybe_kept.forget(space).await;
        Ok(())
    }

    async fn run_claimed(&self, daemon: &dyn Daemon, task: PooledTask) -> Result<Ran> {
        let PooledWork::Start {
            mut launch,
            caller,
            edits,
            asked_at_once: _,
        } = task.work
        else {
            anyhow::bail!("the pooled task of space {} is no start", task.space);
        };
        let caller = decide::replayed_by(caller, task.priority);
        launch.pooled = Some(PooledSpace {
            edits,
            id: task.space.clone(),
            number: task.number,
        });
        let method = Method::Operation(Operation::Launch(LaunchMethod::Launch { launch }));
        let request = Forwarded {
            caller,
            method: serde_json::to_value(method)?,
            summary: format!("the pooled start of space {}", task.space),
            space: Some(task.space.clone()),
            unheard: true,
        };
        let answered = self.serve_forwarded(daemon, request).await?;
        Ok(match crate::forwarding::answered_body(answered.frames) {
            Ok(_) => Ran::Started,
            Err(error) => Ran::Refused(error.context("the claimed start failed")),
        })
    }
}

async fn runs_granted_job(daemon: &dyn Daemon, task: &PooledTask) -> Result<bool> {
    match (task.request.origin.as_deref(), task.job()) {
        (Some(origin), Some(job)) => daemon.pooled_jobs().runs_job(origin, job).await,
        _ => Ok(false),
    }
}

enum Ran {
    Started,
    Refused(anyhow::Error),
}

/// What this machine heard of its bid for the pooled start of `space` from
/// the call's `outcome`, logging a call that failed.
fn heard_of(space: &SpaceId, outcome: Result<BidOutcome>) -> Heard {
    match outcome {
        Ok(BidOutcome::Won { task }) => Heard::Won(task),
        Ok(BidOutcome::Lost) => Heard::Lost,
        Ok(BidOutcome::Pending) => Heard::Pending,
        Err(error) if crate::session::never_heard(&error) => {
            log!(
                "hub: the bid for the pooled start of space {space} never reached the hub: {error:#}"
            );
            Heard::Unsent
        }
        Err(error) => {
            log!("hub: the bid for the pooled start of space {space} failed: {error:#}");
            Heard::Unanswered
        }
    }
}

/// Where `space`, the space of a claim of a space handed over, stands here.
/// An import that a restart cut off from this daemon run goes on setting
/// its workspace up, then queues its agents.
fn arrival(space: Option<&Space>) -> Arrival {
    let Some(space) = space else {
        return Arrival::Absent;
    };
    match space.worktree() {
        Some(worktree) if worktree.state == WorkspaceState::Preparing => Arrival::Preparing,
        _ => Arrival::Prepared,
    }
}
