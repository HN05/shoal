use std::{
    collections::HashMap,
    sync::{
        Mutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use futures_util::future::BoxFuture;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::{
    hub::pool::{Offer, PooledWork},
    model::QueuedJob,
    placement::snapshot::{Capacity, Demand},
    repository::OriginKey,
    test_support::pooled_task,
};
use tokio::sync::{mpsc, oneshot, watch};

use super::*;
use crate::{
    daemon::{ClaimedJob, PooledJobs, PooledStart, Queue},
    pool::holds::HOLD,
    stand_in::{self, StandIn},
    test_support::{Linked, answering_async, join_over, joined},
};

/// This machine's queue, whose admission readmits a late win while it has
/// `room`.
#[derive(Default)]
struct Admission {
    hub: OnceLock<Weak<Hub>>,
    room: AtomicBool,
    wakes: watch::Sender<u32>,
    queued: Mutex<Vec<SpaceId>>,
    started: AtomicBool,
}

#[derive(Clone)]
struct Admitting(Arc<Admission>);

const MEMORY: u64 = 4 << 30;
const JOB: Work = Work::Job {
    memory: Some(MEMORY),
};

impl Queue for Admitting {
    fn queue_room(&self) -> BoxFuture<'_, Result<Capacity>> {
        Box::pin(async { Ok(Capacity::default()) })
    }

    fn repository_demand(&self) -> BoxFuture<'_, Result<HashMap<RepositoryId, Demand>>> {
        Box::pin(async { Ok(HashMap::new()) })
    }

    fn pooled_start<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Option<PooledStart>>> {
        Box::pin(async { Ok(None) })
    }

    fn wake_admission(&self) {
        self.0.wakes.send_modify(|wakes| *wakes += 1);
    }

    fn admit_now(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async {
            let hub = self.0.hub.get().and_then(Weak::upgrade).context("no hub")?;
            if self.0.room.load(Ordering::Relaxed) {
                for offer in hub.pool_offers().await? {
                    let work = if offer.task.handover().is_some() {
                        Work::Handover
                    } else {
                        JOB
                    };
                    hub.hold_pooled((&offer.task.space, None), 0, work).await?;
                }
            }
            Ok(())
        })
    }

    fn start_now<'a>(&'a self, entry: &'a QueueEntryId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { anyhow::bail!("the queue holds no entry {entry}") })
    }

    fn start_won<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(true) })
    }
}

impl PooledJobs for Admitting {
    fn runs_job<'a>(&'a self, _: &'a OriginKey, _: &'a QueuedJob) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(true) })
    }

    fn queue_claimed_job<'a>(
        &'a self,
        task: &'a PooledTask,
    ) -> BoxFuture<'a, Result<QueueEntryId>> {
        self.0.queued.lock().unwrap().push(task.space.clone());
        Box::pin(async { Ok("job".into()) })
    }

    fn claimed_job<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<ClaimedJob>> {
        let queued = self.0.queued.lock().unwrap().contains(space);
        let job = match (queued, self.0.started.load(Ordering::Relaxed)) {
            (true, true) => ClaimedJob::Started,
            (true, false) => ClaimedJob::Waiting,
            (false, _) => ClaimedJob::Gone,
        };
        Box::pin(async move { Ok(job) })
    }

    fn waiting_job<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Option<QueueEntryId>>> {
        Box::pin(async { Ok(None) })
    }

    fn drop_claimed_job<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }
}

type Asked = (Call, oneshot::Sender<Reply>);

struct Machine {
    _root: tempfile::TempDir,
    hub: Arc<Hub>,
    daemon: Arc<dyn Daemon>,
    admission: Arc<Admission>,
    asked: mpsc::UnboundedReceiver<Asked>,
    /// A paused clock moves on its own whenever the runtime waits for the
    /// store's thread, except while a blocking task runs.
    _still: std::sync::mpsc::Sender<()>,
    _link: Option<Linked>,
}

impl Machine {
    async fn linked() -> Self {
        let mut machine = Self::new().await;
        let (ask, asked) = mpsc::unbounded_channel();
        let link = answering_async(move |call| {
            let (answer, answered) = oneshot::channel();
            ask.send((call, answer)).unwrap();
            async move {
                match answered.await {
                    Ok(reply) => reply,
                    Err(_) => std::future::pending().await,
                }
            }
        });
        join_over(&machine.hub, "desk", &link).await;
        (machine.asked, machine._link) = (asked, Some(link));
        machine
    }

    async fn new() -> Self {
        let (still, held) = std::sync::mpsc::channel::<()>();
        tokio::task::spawn_blocking(move || held.recv());
        let root = tempfile::tempdir().unwrap();
        let hub = stand_in::hub(&root, Default::default()).await;
        let admission = Arc::<Admission>::default();
        admission.hub.set(Arc::downgrade(&hub)).unwrap();
        let queue = Admitting(admission.clone());
        let daemon = StandIn::default().queueing(queue.clone(), queue);
        Self {
            _root: root,
            hub,
            daemon: Arc::new(daemon),
            admission,
            asked: mpsc::unbounded_channel().1,
            _still: still,
            _link: None,
        }
    }

    fn keep_bidding(&self) {
        let (hub, daemon) = (self.hub.clone(), self.daemon.clone());
        tokio::spawn(async move { hub.keep_bidding(&daemon).await });
    }

    async fn bid_for(&self, spaces: &[&str]) {
        let offers = (spaces.iter())
            .map(|space| Offer {
                task: job(space),
                scarcity: 2,
            })
            .collect();
        self.hub.keep_offers(&*self.daemon, offers);
        for space in spaces {
            let space = (*space).to_owned().into();
            (self.hub.hold_pooled((&space, None), 0, JOB))
                .await
                .unwrap();
        }
    }

    async fn asked(&mut self) -> Asked {
        self.asked.recv().await.unwrap()
    }

    async fn bids(&mut self) -> (SpaceId, BidId, oneshot::Sender<Reply>) {
        match self.asked().await {
            (Call::Bid { space, bid, .. }, answer) => (space, bid, answer),
            (call, _) => panic!("{call:?}"),
        }
    }

    async fn withdraws(&mut self) -> (SpaceId, Option<BidId>, oneshot::Sender<Reply>) {
        match self.asked().await {
            (Call::WithdrawBid { space, bid }, answer) => (space, bid, answer),
            (call, _) => panic!("{call:?}"),
        }
    }

    async fn confirms(&mut self, space: &str, bid: &BidId) {
        let (call, answer) = self.asked().await;
        let Call::Confirm {
            space: confirmed,
            bid: granted,
            recorded: true,
        } = call
        else {
            panic!("{call:?}")
        };
        assert_eq!((confirmed.as_str(), granted.as_ref()), (space, Some(bid)));
        answer.send(Reply::Delivered).unwrap();
    }

    fn step(&self, space: &str) -> Option<Step> {
        claims::step_of(&self.hub.store.state(), &space.to_owned().into())
    }

    async fn reaches(&self, space: &str, step: Option<Step>) {
        let mut changed = (self.hub.store).watch_records([crate::pool::claims_interest()]);
        while self.step(space) != step {
            changed.changed().await;
        }
    }

    fn holding(&self) -> Vec<SpaceId> {
        let bids = self.hub.open_bids().into_iter();
        let mut spaces: Vec<_> = bids.map(|bid| bid.space).collect();
        spaces.sort();
        spaces
    }

    fn queued(&self) -> Vec<String> {
        let queued = self.admission.queued.lock().unwrap();
        queued.iter().map(ToString::to_string).collect()
    }

    async fn expire(&mut self, space: &str) -> BidId {
        self.keep_bidding();
        self.bid_for(&[space]).await;
        let (_, bid, unanswered) = self.bids().await;
        tokio::time::advance(HOLD).await;
        self.reaches(space, Some(Step::Expired)).await;
        drop(unanswered);
        bid
    }
}

fn job(space: &str) -> PooledTask {
    let mut task = pooled_task(space, 7, "laptop", (None, 10));
    task.request.origin = Some(OriginKey::of("forge.example/team/repo"));
    task.work = PooledWork::CiJob {
        job: Box::new(
            serde_json::from_value(serde_json::json!({
                "job": {"handle": space, "id": 1, "run": 1, "name": "musl-tests", "labels": ["shoal"]},
                "run": {"url": "https://forge.example/team/repo/actions/runs/1", "commit": "abc", "trigger": "other"},
            }))
            .unwrap(),
        ),
    };
    task
}

fn won(space: &str, bid: &BidId) -> Reply {
    Reply::Bid(BidOutcome::Won {
        task: Box::new(job(space)),
        bid: Some(bid.clone()),
    })
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_bid_frees_its_room_after_three_seconds_whatever_else_waits() {
    let mut machine = Machine::linked().await;
    machine.keep_bidding();
    machine.bid_for(&["first"]).await;
    let (_, _, _first) = machine.bids().await;
    tokio::time::advance(Duration::from_secs(1)).await;
    machine.bid_for(&["second"]).await;
    let (_, _, _second) = machine.bids().await;
    let [first, second] = ["first", "second"].map(|space| SpaceId::from(space.to_owned()));
    assert_eq!(machine.holding(), [first, second.clone()]);

    let mut wakes = machine.admission.wakes.subscribe();
    tokio::time::advance(HOLD - Duration::from_secs(1)).await;
    wakes.changed().await.unwrap();
    assert_eq!(machine.holding(), [second]);
    assert_eq!(machine.step("first"), Some(Step::Expired));

    tokio::time::advance(Duration::from_secs(1)).await;
    wakes.changed().await.unwrap();
    assert_eq!(machine.holding(), Vec::<SpaceId>::new());
}

#[tokio::test(start_paused = true)]
async fn an_open_bid_names_its_task_and_what_it_holds() {
    let mut machine = Machine::linked().await;
    machine.keep_bidding();
    machine.bid_for(&["pooled"]).await;
    let (.., _unanswered) = machine.bids().await;
    let bids = machine.hub.open_bids();
    assert_eq!(bids.len(), 1);
    assert_eq!(bids[0].work, JOB);
    assert_eq!(bids[0].task.number, 7);
    assert_eq!(bids[0].task.job.as_deref(), Some("musl-tests"));
}

#[tokio::test(start_paused = true)]
async fn a_lost_bid_frees_its_room_at_once_and_makes_no_other_for_that_offer() {
    let mut machine = Machine::linked().await;
    machine.keep_bidding();
    machine.bid_for(&["pooled"]).await;
    let mut wakes = machine.admission.wakes.subscribe();
    let (_, _, answer) = machine.bids().await;
    answer.send(Reply::Bid(BidOutcome::Lost)).unwrap();
    wakes.changed().await.unwrap();
    assert_eq!(machine.step("pooled"), None);
    assert!(machine.hub.pool_offers().await.unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_timely_win_turns_its_reservation_into_one_queued_job() {
    let mut machine = Machine::linked().await;
    machine.keep_bidding();
    machine.bid_for(&["pooled"]).await;
    let (_, bid, answer) = machine.bids().await;
    answer.send(won("pooled", &bid)).unwrap();
    machine.confirms("pooled", &bid).await;
    assert_eq!(machine.holding(), Vec::<SpaceId>::new());
    tokio::time::advance(HOLD * 2).await;
    assert_eq!(machine.step("pooled"), Some(Step::Recorded));
    assert_eq!(machine.queued(), ["pooled"]);
}

#[tokio::test(start_paused = true)]
async fn a_late_win_starts_where_admission_has_room_again() {
    let mut machine = Machine::linked().await;
    let bid = machine.expire("pooled").await;
    machine.admission.room.store(true, Ordering::Relaxed);
    let (_, withdrawn, answer) = machine.withdraws().await;
    assert_eq!(withdrawn.as_ref(), Some(&bid));
    answer.send(won("pooled", &bid)).unwrap();
    machine.confirms("pooled", &bid).await;
    assert_eq!(machine.queued(), ["pooled"]);
    assert_eq!(machine.step("pooled"), Some(Step::Recorded));
}

#[tokio::test(start_paused = true)]
async fn a_late_win_without_room_goes_back_to_the_pool_unstarted() {
    let mut machine = Machine::linked().await;
    let bid = machine.expire("pooled").await;
    let (_, _, answer) = machine.withdraws().await;
    answer.send(won("pooled", &bid)).unwrap();
    let (call, answer) = machine.asked().await;
    let Call::Unclaim {
        space,
        bid: returned,
    } = call
    else {
        panic!("{call:?}")
    };
    assert_eq!((space.as_str(), returned), ("pooled", Some(bid)));
    let claimed = machine.step("pooled");
    assert_eq!(claimed, Some(Step::Returning), "until the hub has it back");
    answer.send(Reply::Delivered).unwrap();
    machine.reaches("pooled", None).await;
    assert_eq!(machine.queued(), Vec::<String>::new());
}

#[tokio::test(start_paused = true)]
async fn a_started_job_whose_confirmation_was_lost_is_confirmed_again_without_room() {
    let mut machine = Machine::linked().await;
    let bid = BidId::generate();
    let space = SpaceId::from("pooled".to_owned());
    machine.admission.queued.lock().unwrap().push(space);
    machine.admission.started.store(true, Ordering::Relaxed);
    let (hub, daemon) = (machine.hub.clone(), machine.daemon.clone());
    let granted = bid.clone();
    let recording = tokio::spawn(async move {
        hub.record_granted(&*daemon, &job("pooled"), Some(&granted))
            .await
    });
    machine.confirms("pooled", &bid).await;
    recording.await.unwrap().unwrap();
    assert_eq!(machine.queued(), ["pooled"], "it is not queued again");
}

#[tokio::test(start_paused = true)]
async fn an_expired_bid_asks_until_the_hub_answers_and_holds_no_room_meanwhile() {
    let mut machine = Machine::linked().await;
    machine.expire("pooled").await;
    for _ in 0..3 {
        let (_, _, answer) = machine.withdraws().await;
        let failed = Reply::Failed {
            message: "the hub is restarting".into(),
        };
        answer.send(failed).unwrap();
        assert_eq!(machine.holding(), Vec::<SpaceId>::new());
        assert!(machine.hub.pool_offers().await.unwrap().is_empty());
        while machine.asked.is_empty() {
            tokio::time::advance(LOOK_EVERY).await;
            tokio::task::yield_now().await;
        }
    }
    let (_, _, answer) = machine.withdraws().await;
    answer.send(Reply::Bid(BidOutcome::Lost)).unwrap();
    machine.reaches("pooled", None).await;
}

#[tokio::test(start_paused = true)]
async fn a_grant_at_the_deadline_needs_readmission_even_before_the_timer_runs() {
    let machine = Machine::linked().await;
    machine.bid_for(&["pooled"]).await;
    let task = job("pooled");
    let bid = claims::bid_of(&machine.hub.store.state(), &task.space).unwrap();
    tokio::time::advance(HOLD).await;
    let taken = machine.hub.take_grant(&task, Some(&bid)).await.unwrap();
    assert_eq!(taken, claims::Taken::Late);
    assert_eq!(machine.step("pooled"), Some(Step::Expired));
    assert!(machine.holding().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_grant_seen_first_after_restart_cannot_take_the_old_reservation() {
    let machine = Machine::linked().await;
    let task = job("pooled");
    let old = BidId::generate();
    let made = old.clone();
    let space = task.space.clone();
    machine
        .hub
        .store
        .write(move |tx| {
            claims::bid(tx, (&space, None), 0, JOB, made);
            Ok(())
        })
        .await
        .unwrap();
    let taken = machine.hub.take_grant(&task, Some(&old)).await.unwrap();
    assert_eq!(taken, claims::Taken::Late);
    assert_eq!(machine.step("pooled"), Some(Step::Expired));
}

#[tokio::test(start_paused = true)]
async fn a_restart_gives_an_old_bid_no_more_time() {
    let mut machine = Machine::linked().await;
    let old = BidId::generate();
    let made = old.clone();
    (machine.hub.store)
        .write(move |tx| {
            let space = "pooled".to_owned().into();
            claims::bid(tx, (&space, None), 0, JOB, made);
            Ok(())
        })
        .await
        .unwrap();
    let mut wakes = machine.admission.wakes.subscribe();
    machine.keep_bidding();
    wakes.changed().await.unwrap();
    assert_eq!(machine.step("pooled"), Some(Step::Expired));
    let (_, withdrawn, _) = machine.withdraws().await;
    assert_eq!(withdrawn, Some(old), "it asks, and makes no new bid");
}

#[tokio::test(start_paused = true)]
async fn a_bid_that_never_left_is_forgotten_at_once() {
    let machine = Machine::new().await;
    (machine.hub.store)
        .write(|tx| crate::membership::save(tx, &joined("desk", false)))
        .await
        .unwrap();
    machine.bid_for(&["pooled"]).await;
    let mut wakes = machine.admission.wakes.subscribe();
    machine.keep_bidding();
    wakes.changed().await.unwrap();
    assert_eq!(machine.step("pooled"), None);
}

#[tokio::test(start_paused = true)]
async fn a_late_handover_imports_once_only_if_admission_finds_room() {
    use crate::pool::imports::Continued;
    use shoal_protocol::hub::packages::Departure;

    for room in [false, true] {
        let mut machine = Machine::linked().await;
        let imported = Arc::default();
        let queue = Admitting(machine.admission.clone());
        let daemon = StandIn::default()
            .continuing(Arc::clone(&imported))
            .queueing(queue.clone(), queue);
        let task = crate::test_support::handed_task("handed");
        let space = task.space.clone();
        let made = space.clone();
        let bid = BidId::generate();
        let old = bid.clone();
        machine
            .hub
            .store
            .write(move |tx| {
                claims::bid(tx, (&made, None), 0, Work::Handover, old.clone());
                claims::expire(tx, &made, Some(&old));
                Ok(())
            })
            .await
            .unwrap();
        machine.admission.room.store(room, Ordering::Relaxed);
        let hub = machine.hub.clone();
        let importing = hub.continue_here(&daemon, &space, ("laptop", Departure::WentDark, false));
        let answer = async {
            let (asked, withdrawn, answer) = machine.withdraws().await;
            assert_eq!((&asked, withdrawn.as_ref()), (&space, Some(&bid)));
            answer
                .send(Reply::Bid(BidOutcome::Won {
                    task: Box::new(task),
                    bid: Some(bid),
                }))
                .unwrap();
        };
        let (result, ()) = tokio::join!(importing, answer);
        assert_eq!(
            result.unwrap(),
            if room {
                Continued::Here
            } else {
                Continued::NoRoom
            }
        );
        assert_eq!(
            *imported.lock().unwrap(),
            room.then_some(space).into_iter().collect::<Vec<_>>()
        );
        assert_eq!(machine.step("handed"), None);
    }
}
