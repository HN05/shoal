//! The loop every machine of a hub runs over the pool: it records the
//! starts and CI jobs the hub granted it, settles the claims whose agents
//! have yet to start, gives back the jobs it cannot start, bids for the
//! starts its admission picked, reads the starts the hub offers its queue,
//! and claims the next CI job it has room for.
use shoal_selectors::Selector;
use std::{collections::HashMap, sync::Arc};

use anyhow::Result;
use shoal_ids::{delivery_ids::DeliveryId, queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        pool::{BidOutcome, CarriedLogin, Claimable, PooledTask, PooledWork},
        routing::{Forwarded, Told, ToldAbout, ToldRecord},
    },
    launches::PooledSpace,
    protocol::{LaunchMethod, Method, Operation},
};
use tokio::time::Instant;

use super::{
    claims::{self, Claimed, Step, Work},
    decide::{self, Grants, LOOK_EVERY, Record, RecordJob, Settle, SettleJob},
};
use crate::{Hub, daemon::Daemon, log};

/// When this machine first could claim each CI job, which its claim's delay
/// counts from. It keeps the time while the task stays in the pool, so the
/// wait goes on while another machine holds the task and may give it back.
/// A restart forgets them, so it claims at once.
type Seen = HashMap<SpaceId, Instant>;

/// When this machine gave back each CI job it claimed, which it leaves to
/// other machines a while. A restart forgets them.
#[derive(Default)]
struct JobTimes {
    given_back: HashMap<SpaceId, Instant>,
}

impl JobTimes {
    /// The jobs this machine gave back lately, which it leaves to the other
    /// machines at `now`, forgetting those it may claim again.
    fn held_back(&mut self, now: Instant) -> &HashMap<SpaceId, Instant> {
        (self.given_back).retain(|_, given_back| !decide::reclaims(*given_back, now));
        &self.given_back
    }
}

impl Hub {
    /// Tend the pool until the daemon stops, while this machine is the hub
    /// or a member of one: every [`LOOK_EVERY`], and at once when the hub's
    /// pool changed or this machine's admission picked a pooled start.
    pub(crate) async fn keep_tending_pool(&self, daemon: &Arc<dyn Daemon>) {
        let (mut seen, mut jobs) = (Seen::new(), JobTimes::default());
        let mut failing = None;
        loop {
            match self.tend_pool(&**daemon, &mut seen, &mut jobs).await {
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

    /// Bid for the starts this machine's admission picked, settle its
    /// claims, record the tasks the hub granted it, read its offers again,
    /// then claim the next CI job it has room for.
    async fn tend_pool(
        &self,
        daemon: &dyn Daemon,
        seen: &mut Seen,
        jobs: &mut JobTimes,
    ) -> Result<()> {
        let _turn = self.pool_turn.lock().await;
        // A machine that goes dark takes nothing new; its hand-over carries
        // the starts it claimed, and it gives back the jobs that wait here.
        if self.going_dark() {
            seen.clear();
            self.keep_offers(daemon, Vec::new());
            return self.settle_jobs(daemon, true, jobs).await;
        }
        if self.this_machine(daemon).await?.is_none() {
            seen.clear();
            self.keep_offers(daemon, Vec::new());
            return self.drop_bids(daemon).await;
        }
        // First, so a bid the hub cannot hear frees its slot while the hub
        // stays out of reach.
        self.settle_bids(daemon).await?;
        let room = daemon.queue().queue_room().await?;
        let held = (self.grants(daemon).await?.into_iter())
            .map(|entry| (entry.task.space, entry.task.assignees))
            .collect();
        self.settle_claims(daemon, &Grants(held)).await?;
        self.settle_jobs(daemon, !decide::admits(&room), jobs)
            .await?;
        // Read again: settling confirmed some, which must not run again.
        self.record_granted_tasks(daemon).await?;
        self.refresh_offers(daemon).await?;
        if !decide::admits(&room) {
            seen.clear();
            return Ok(());
        }
        self.claim_next(daemon, jobs, seen).await
    }

    /// Record the tasks the hub granted this machine now, as `shoal queue
    /// start` asks through the hub, taking the pool's turn.
    pub(crate) async fn record_grants(&self, daemon: &dyn Daemon) -> Result<()> {
        let _turn = self.pool_turn.lock().await;
        self.record_granted_tasks(daemon).await
    }

    /// Record each task the hub granted this machine. One that fails leaves
    /// the others, and this pass's claim, to go on.
    async fn record_granted_tasks(&self, daemon: &dyn Daemon) -> Result<()> {
        for granted in self.grants(daemon).await? {
            if let Err(error) = self.record_granted(daemon, &granted.task).await {
                let space = &granted.task.space;
                log!("hub: could not record the pooled task of space {space}: {error:#}");
            }
        }
        Ok(())
    }

    /// Bid for each start this machine's admission picked, with the
    /// capacity it has now: record the starts it won, and free the slots
    /// of those it lost.
    async fn settle_bids(&self, daemon: &dyn Daemon) -> Result<()> {
        let bidding = claims::bidding(&self.store.state());
        if bidding.is_empty() {
            return Ok(());
        }
        let capacity = daemon.queue().queue_room().await?;
        let bids = (bidding.iter())
            .map(|claimed| self.bid(daemon, &claimed.space, capacity.clone(), claimed.displaces));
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

    /// Act on how the bid for the pooled start of `space` ended.
    async fn settle_bid(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        outcome: Result<BidOutcome>,
    ) -> Result<()> {
        match outcome {
            Ok(BidOutcome::Won { task }) => {
                log!("hub: this machine won the pooled start of space {space}");
                self.record_granted(daemon, &task).await
            }
            Ok(BidOutcome::Lost) => self.drop_bid(daemon, space).await,
            // The hub holds no grant of a bid it never heard.
            Err(error) if crate::session::never_heard(&error) => {
                log!(
                    "hub: the bid for the pooled start of space {space} never reached the hub: {error:#}"
                );
                self.drop_bid(daemon, space).await
            }
            // The hub may have granted it, so the claim keeps its slot and
            // the next pass asks again how the bid stands.
            Err(error) => {
                log!("hub: the bid for the pooled start of space {space} failed: {error:#}");
                Ok(())
            }
        }
    }

    /// Forget every bid of this machine, which is in no hub to grant them,
    /// freeing the slots they held.
    async fn drop_bids(&self, daemon: &dyn Daemon) -> Result<()> {
        let dropped = (self.store)
            .write(|tx| Ok(claims::forget_bidding(tx)))
            .await?;
        if dropped {
            daemon.queue().wake_admission();
        }
        Ok(())
    }

    /// Forget the bid for the start of `space`, freeing the slot it held.
    async fn drop_bid(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        let space = space.clone();
        (self.store)
            .write(move |tx| {
                if claims::step_of(&tx.state(), &space) == Some(Step::Bidding) {
                    claims::forget(tx, &space);
                }
                Ok(())
            })
            .await?;
        daemon.queue().wake_admission();
        Ok(())
    }

    /// Do what each claim this machine records needs, where the hub holds
    /// `grants`.
    async fn settle_claims(&self, daemon: &dyn Daemon, grants: &Grants) -> Result<()> {
        for claimed in claims::all(&self.store.state()) {
            // A job's claim settles as `settle_jobs` decides.
            if claimed.work != Work::Start {
                continue;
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

    /// Whether something keeps the space `space` here: the user holds it,
    /// `shoal done` marked its work done, or a space was started below it,
    /// which its removal would take.
    async fn kept_here(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<bool> {
        let found = daemon.spaces().find_space(space).await?;
        let done = found.is_some_and(|found| found.completion.is_some());
        Ok(done
            || daemon.spaces().user_holds(space).await?
            || self.has_children(daemon, space).await?)
    }

    /// Whether a space below `space` runs here, on another machine, or
    /// waits in the hub's pool.
    async fn has_children(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<bool> {
        let within = daemon.spaces().spaces_within(Some(space)).await?;
        if within.iter().any(|below| &below.id != space) {
            return Ok(true);
        }
        let Some((_, directory)) = self.directory_or_known(daemon).await? else {
            return Ok(false);
        };
        let mut spaces = directory.tree_spaces();
        Ok(spaces.any(|listed| listed.space.parent.as_ref() == Some(space)))
    }

    /// Give back to the pool every CI job this machine claimed that waits
    /// here, as it goes dark.
    pub(crate) async fn give_back_jobs(&self, daemon: &dyn Daemon) -> Result<()> {
        let _turn = self.pool_turn.lock().await;
        self.settle_jobs(daemon, true, &mut JobTimes::default())
            .await
    }

    /// Give back to the pool the CI job of `space` this machine claimed,
    /// which waits here and cannot start, as when its repository's permit
    /// pool filled between its grant and its runner's claim. Returns
    /// whether it gave the job back: one admission took meanwhile stays.
    pub async fn give_back_job(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<bool> {
        let _turn = self.pool_turn.lock().await;
        self.give_back(daemon, space).await
    }

    /// Do what each CI job this machine claimed needs, as decide::settle_job
    /// decides while the machine goes `dark` or not: keep one that waits
    /// here, forget the claim of one admission started, and give back to
    /// the pool one that cannot start here or left the queue here.
    async fn settle_jobs(
        &self,
        daemon: &dyn Daemon,
        dark: bool,
        jobs: &mut JobTimes,
    ) -> Result<()> {
        let claimed = (claims::all(&self.store.state()).into_iter())
            .filter(|claimed| claimed.work != Work::Start);
        for claimed in claimed {
            let space = claimed.space;
            let settled = async {
                let job = daemon.pooled_jobs().claimed_job(&space).await?;
                let settle = decide::settle_job(claimed.step, job, dark);
                self.apply_settle_job(daemon, &space, settle).await
            };
            match settled.await {
                Ok(true) => _ = jobs.given_back.insert(space, Instant::now()),
                Ok(false) => {}
                Err(error) => {
                    log!("hub: could not settle the claimed job of space {space}: {error:#}");
                }
            }
        }
        Ok(())
    }

    /// Do `settle` for the job of `space`, returning whether this machine
    /// gave the job back as one it could not start.
    async fn apply_settle_job(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        settle: SettleJob,
    ) -> Result<bool> {
        match settle {
            SettleJob::Keep => Ok(false),
            SettleJob::Forget => self.forget_claim(space).await.map(|()| false),
            SettleJob::GiveBack => self.give_back(daemon, space).await,
            SettleJob::Release => self.release_job(daemon, space).await.map(|()| false),
        }
    }

    /// Take the job of `space` out of the queue here, then give it back to
    /// the pool, returning whether it still waited here. Taken out first,
    /// so neither machine starts it while the pool hands it to another.
    async fn give_back(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<bool> {
        if !daemon.pooled_jobs().drop_claimed_job(space).await? {
            return Ok(false);
        }
        log!("hub: this machine gives the claimed job of space {space} back to the pool");
        self.release_job(daemon, space).await.map(|()| true)
    }

    /// Give the job of `space` back to the pool, then forget its claim.
    async fn release_job(&self, daemon: &dyn Daemon, space: &SpaceId) -> Result<()> {
        self.unclaim_job(daemon, space).await?;
        self.forget_claim(space).await
    }

    /// Queue the CI job of `task`, which the hub granted this machine, and
    /// confirm it: the claim first, then the job, unless an earlier pass
    /// queued it, as [`decide::record_job`] decides. Returns the entry it
    /// queued, none where it only confirmed the job. One this machine cannot
    /// queue goes back to the pool, and fails.
    pub(super) async fn record_granted_job(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
    ) -> Result<Option<QueueEntryId>> {
        let space = &task.space;
        self.claim_step(task).await?;
        let here = daemon.pooled_jobs().claimed_job(space).await?;
        let queued = match decide::record_job(here) {
            RecordJob::Queue => match daemon.pooled_jobs().queue_claimed_job(task).await {
                Ok(entry) => Some(entry),
                Err(error) => {
                    self.confirm_task(daemon, space, false).await?;
                    self.forget_claim(space).await?;
                    return Err(error.context(format!("queueing the claimed job of space {space}")));
                }
            },
            RecordJob::Confirm => None,
        };
        self.set_claim_step(task, Step::Recorded).await?;
        self.confirm_task(daemon, space, true).await?;
        Ok(queued)
    }

    /// Record the start of `task`, which the hub granted this machine, and
    /// confirm it: the claim first, then the space, unless an earlier run
    /// here recorded it whole. One cut off between its space and its launch
    /// goes and is recorded again, unless something keeps it.
    pub(super) async fn record_granted(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
    ) -> Result<()> {
        if task.job().is_some() {
            return self.record_granted_job(daemon, task).await.map(drop);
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

    /// Run the start of `task`, which the hub granted this machine, then
    /// record and confirm it; give the grant up where this machine refuses
    /// the start, which no retry here changes.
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

    /// End the pooled start of `task`, which this machine refused with
    /// `error`: tell the space above, or the user, why, then confirm the
    /// grant, which drops its row, and forget the claim. Nothing of it was
    /// recorded here.
    async fn give_up_grant(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
        error: &anyhow::Error,
    ) -> Result<()> {
        self.tell_start_failed(daemon, task, error).await?;
        self.confirm_task(daemon, &task.space, false).await?;
        self.forget_claim(&task.space).await
    }

    /// Tell the space above the pooled start of `task`, or the user, that
    /// this machine refused it with `error`, so it left the pool.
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

    /// Keep here the space of `task`, which a crash cut off before its
    /// launch was queued and something keeps: tell the space above how its
    /// agent starts, then settle the claim, confirming the grant so it never
    /// runs the start again.
    async fn keep_cut_off(&self, daemon: &dyn Daemon, task: &PooledTask) -> Result<()> {
        let message = decide::kept_notice(task.number, &task.name);
        self.tell_above(daemon, task, message).await?;
        self.settle_forgotten(daemon, (&task.space, &task.assignees), true)
            .await
    }

    /// Tell the space above the pooled start of `task`, or the user,
    /// `message` about it.
    async fn tell_above(
        &self,
        daemon: &dyn Daemon,
        task: &PooledTask,
        message: String,
    ) -> Result<()> {
        let told = Told {
            above: task.parent.clone().unwrap_or_else(SpaceId::root),
            about: Some(ToldAbout {
                space: task.space.clone(),
                name: task.name.clone(),
            }),
            for_user: true,
            exact: false,
            record: ToldRecord::Alert {
                kind: AlertKind::StartFailed,
                message,
                files: Vec::new(),
            },
            delivery: DeliveryId::generate(),
        };
        self.send_told(daemon, told).await
    }

    /// The step of this machine's claim of `task`, recording the claim
    /// first where it has none, and moving a bid the grant won on to its
    /// recording.
    async fn claim_step(&self, task: &PooledTask) -> Result<Step> {
        let granted = task.clone();
        (self.store)
            .write(move |tx| {
                let step = match claims::step_of(&tx.state(), &granted.space) {
                    Some(Step::Bidding) => {
                        claims::set(tx, &granted.space, Step::Claimed);
                        Step::Claimed
                    }
                    Some(step) => step,
                    None => {
                        claims::claim(tx, &granted.space, claims::Work::of(&granted));
                        Step::Claimed
                    }
                };
                Ok(step)
            })
            .await
    }

    /// Claim the CI job this machine may claim now, if any, once its delay
    /// counted from when `seen` first saw it passed, and record it.
    async fn claim_next(
        &self,
        daemon: &dyn Daemon,
        jobs: &mut JobTimes,
        seen: &mut Seen,
    ) -> Result<()> {
        let now = Instant::now();
        let claimable = (self.claimable_now(daemon, jobs, now)).await?;
        self.note_sightings(daemon, &claimable, seen, now).await?;
        let Some(next) = decide::next_claim(&claimable, seen, now) else {
            return Ok(());
        };
        let space = next.task.space.clone();
        seen.remove(&space);
        let Some(task) = self.claim_task(daemon, &space).await? else {
            return Ok(());
        };
        log!("hub: this machine claimed the pooled job of space {space}");
        self.record_granted(daemon, &task).await
    }

    /// The pooled CI jobs this machine may claim at `now`: those its runner
    /// takes, but for the jobs it gave back lately and those it claimed
    /// already, which are recorded here.
    async fn claimable_now(
        &self,
        daemon: &dyn Daemon,
        jobs: &mut JobTimes,
        now: Instant,
    ) -> Result<Vec<Claimable>> {
        let held_back = jobs.held_back(now);
        let claimed = self.claimed_spaces().await?;
        let mut fitting = Vec::new();
        for task in self.claimable(daemon).await? {
            let space = &task.task.space;
            if held_back.contains_key(space) || claimed.contains(space) {
                continue;
            }
            if self.takes_job(daemon, &task).await? {
                fitting.push(task);
            }
        }
        Ok(fitting)
    }

    /// Whether this machine's runner takes the CI job of `task`.
    async fn takes_job(&self, daemon: &dyn Daemon, task: &Claimable) -> Result<bool> {
        let origin = task.task.request.origin.as_deref();
        match (task.task.job(), origin) {
            (Some(job), Some(origin)) => daemon.pooled_jobs().takes_job(origin, job).await,
            _ => Ok(false),
        }
    }

    /// Keep in `seen` when this machine first saw each of `claimable`, at
    /// `now` for a new one, forgetting the tasks that left the pool.
    async fn note_sightings(
        &self,
        daemon: &dyn Daemon,
        claimable: &[Claimable],
        seen: &mut Seen,
        now: Instant,
    ) -> Result<()> {
        let pooled: Vec<SpaceId> = (self.pool_entries(daemon).await?.into_iter())
            .map(|entry| entry.task.space)
            .collect();
        seen.retain(|space, _| pooled.contains(space));
        for claimable in claimable {
            seen.entry(claimable.task.space.clone()).or_insert(now);
        }
        Ok(())
    }

    /// The pooled spaces this machine claims, which it records here.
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

    /// Forget the claim of `space`, whose launch was recorded, once the hub
    /// dropped its grant: a grant still outstanding would find no claim
    /// here and run its start again, undoing a cancel. A confirmation the
    /// hub already has changes nothing. The space is `recorded` here still,
    /// or a removal took it; one recorded here takes on the user's logins
    /// its grant `carried` first.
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
        let space = space.clone();
        (self.store)
            .write(move |tx| {
                claims::forget(tx, &space);
                Ok(())
            })
            .await
    }

    /// Run the start of `task`, which this machine claimed, here as its
    /// caller's, under the space's ID and number. A daemon that answers
    /// with an error refused it; one this machine could not ask fails.
    async fn run_claimed(&self, daemon: &dyn Daemon, task: PooledTask) -> Result<Ran> {
        let PooledWork::Start { mut launch, caller } = task.work else {
            anyhow::bail!("the pooled task of space {} is no start", task.space);
        };
        let caller = decide::replayed_by(caller, task.priority);
        launch.pooled = Some(PooledSpace {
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

/// How the start of a claimed task ran here.
enum Ran {
    Started,
    Refused(anyhow::Error),
}
