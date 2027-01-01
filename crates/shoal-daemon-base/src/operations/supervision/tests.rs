use std::{
    sync::{Mutex, atomic::Ordering},
    time::Duration,
};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    links::revert::RevertOutcome,
    paths::Paths,
    protocol::operations::{Failure, Outcome, Progress, Report, Step},
};
use shoal_store::operations::OperationId;
use tokio::{sync::mpsc, time::Instant};

use super::*;
use crate::{
    claims::{ClaimKind, Claims, Wanted},
    operations::{ENDED_KEPT_FOR, Records, RevertRecords, fake},
};
use RecordedStep::{Advanced, Finished};

struct Record {
    current: Mutex<Option<Binding>>,
    losses: mpsc::UnboundedSender<bool>,
    cleanup: bool,
    answered: std::sync::atomic::AtomicBool,
}

impl RevertRecords for Record {
    fn assign_revert(
        &self,
        _: &Write<'_>,
        _: OperationId,
        claim: ClaimId,
        worker: &str,
    ) -> Result<()> {
        *self.current.lock().unwrap() = Some(Binding {
            claim,
            worker: worker.into(),
        });
        Ok(())
    }
}

impl Owner for Record {
    fn assign(&self, _: &Write<'_>, previous: &Binding, next: &str) -> Result<()> {
        let mut current = self.current.lock().unwrap();
        let recorded = current.as_mut().unwrap();
        ensure!(
            recorded.claim == previous.claim && recorded.worker == previous.worker,
            "stale assignment"
        );
        recorded.worker = next.into();
        Ok(())
    }

    fn answered(&self, body: &shoal_protocol::protocol::Body) {
        if matches!(body, shoal_protocol::protocol::Body::Ok) {
            self.answered.store(true, Ordering::SeqCst);
        }
    }

    fn recover(&self, lost: Binding, cancelled: bool) -> BoxFuture<'_, Result<Recovery>> {
        Box::pin(async move {
            let current = self.current.lock().unwrap();
            let recorded = current.as_ref().unwrap();
            assert_eq!(recorded.worker, lost.worker);
            assert_eq!(recorded.claim, lost.claim);
            self.losses.send(cancelled).unwrap();
            Ok(if cancelled && !self.cleanup {
                Recovery::Finish(failure("cancelled"))
            } else if self.answered.swap(false, Ordering::SeqCst) {
                Recovery::Advanced
            } else {
                Recovery::Resume
            })
        })
    }
}

struct Fixture {
    operations: Arc<Operations>,
    id: String,
    claim: ClaimId,
    entry: Arc<Entry>,
    losses: mpsc::UnboundedReceiver<bool>,
    _root: tempfile::TempDir,
}

async fn start(cleanup: bool) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store(root.path().join("state.db"))
        .await
        .unwrap();
    let claims = Claims::new(store.clone(), Arc::default());
    let claim = claims
        .try_take(Wanted::sole(ClaimKind::OperationStep))
        .await
        .unwrap()
        .unwrap();
    let carrier = claim.id();
    let (tx, losses) = mpsc::unbounded_channel();
    let record = Arc::new(Record {
        current: Mutex::default(),
        losses: tx,
        cleanup,
        answered: Default::default(),
    });
    let records = Records {
        reverts: record.clone(),
        ..Records::default()
    };
    let operations = Arc::new(Operations::new(
        Paths::for_test(root.path()),
        Arc::default(),
        store,
        records,
    ));
    operations.fake_workers();
    let caller = Caller::of_space(SpaceId::generate());
    let reserved = operations
        .record_revert(caller.space_id.clone(), 7.into(), claim, &caller)
        .await
        .unwrap();
    let env = BTreeMap::from([("LANG".into(), "C".into())]);
    let id = reserved.start_supervised(Some(env), record).await.unwrap();
    let entry = operations.get(&id).unwrap();
    Fixture {
        operations,
        id,
        entry,
        claim: carrier,
        losses,
        _root: root,
    }
}

fn failure(message: &str) -> Ended {
    Ended::Failed(Failure::Failed {
        message: message.into(),
    })
}

impl Fixture {
    async fn worker(&self, attempt: u64) -> fake::Fake {
        let mut changed = self.entry.watch();
        let worker = format!("{}/{attempt}", self.id);
        loop {
            if let Some(worker) = fake::try_take(&worker) {
                return worker;
            }
            changed.changed().await.unwrap();
        }
    }

    fn binding(&self, worker: &fake::Fake) -> Binding {
        Binding {
            claim: self.claim,
            worker: worker.order.id.clone(),
        }
    }

    async fn ended(&self) -> Ended {
        self.operations.ended(&self.id).await.unwrap()
    }
}

#[tokio::test]
async fn replacement_keeps_scope_progress_and_the_terminal_decision() {
    let mut f = start(false).await;
    let mut first = f.worker(1).await;
    let old = f.binding(&first);
    let token = first.token.clone().unwrap();
    let request = f.operations.worker_request(&token).unwrap();
    first.stdout("before").await;
    f.entry
        .worker_report(Some(1), &Report::Ended(failure("transport")))
        .unwrap();
    assert!(f.entry.ending().is_none());
    let env = first.env.clone().unwrap();
    first.exit(1);
    while f.operations.caller(&token).is_some() {
        tokio::task::yield_now().await;
    }
    assert!(f.losses.try_recv().is_err());
    assert!(f.operations.runs(&f.id));
    assert!(f.operations.gates.try_quiesce().is_none());
    drop(request);
    let second = f.worker(2).await;
    let acting = f.operations.caller(second.token.as_ref().unwrap()).unwrap();
    assert!(f.entry.started_by(&acting));
    assert_eq!(second.env.as_ref(), Some(&env));
    assert!(
        f.entry
            .worker_report(Some(1), &Report::Step(Step::Pushed))
            .is_err()
    );
    assert!(
        f.operations
            .recorded_step(&old, Finished(failure("late")))
            .is_err()
    );
    f.entry
        .worker_report(Some(2), &Report::Step(Step::Pushed))
        .unwrap();
    let (events, end) = f.entry.events_from(1);
    assert!(end.is_none());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].index, 1);
    assert_eq!(events[0].progress, Progress::Step { step: Step::Pushed });
    let result = RevertOutcome {
        workspace: None,
        outcome: None,
        warning: Some("kept".into()),
    };
    let success = Ended::Succeeded(Box::new(Outcome::Reverted(Box::new(result))));
    let current = f.binding(&second);
    let wrong = Binding {
        claim: ClaimId::for_test(-1),
        ..current.clone()
    };
    assert!(f.operations.recorded_step(&wrong, Advanced).is_err());
    f.operations
        .recorded_step(&current, Finished(success))
        .unwrap();
    assert!(
        f.operations
            .recorded_step(&current, Finished(failure("duplicate")))
            .is_err()
    );
    second.exit(9);
    let Ended::Succeeded(outcome) = f.ended().await else {
        panic!("lost the owner's result")
    };
    assert!(
        matches!(*outcome, Outcome::Reverted(ref result) if result.warning.as_deref() == Some("kept")),
        "{outcome:?}"
    );
    assert!(
        f.entry
            .worker_report(Some(2), &Report::Ended(failure("late")))
            .is_err()
    );
    assert!(matches!(
        f.entry.events_from(0).1,
        Some(Ended::Succeeded(_))
    ));
}

#[tokio::test(start_paused = true)]
async fn launch_failure_and_output_do_not_reset_backoff_but_a_recorded_step_does() {
    let mut f = start(false).await;
    let first = f.worker(1).await;
    let start = Instant::now();
    f.operations.fail_next_start();
    first.exit(1);
    assert_eq!(f.losses.recv().await, Some(false));
    assert_eq!(f.losses.recv().await, Some(false));
    assert_eq!(start.elapsed(), Duration::ZERO);
    for (attempt, seconds) in (3..).zip([1, 2, 4, 8, 16, 32, 60, 60]) {
        let before = Instant::now();
        let mut worker = f.worker(attempt).await;
        assert_eq!(before.elapsed(), Duration::from_secs(seconds));
        worker.stdout("started").await;
        f.entry
            .worker_report(Some(attempt), &Report::Step(Step::PushStarted))
            .unwrap();
        if attempt == 10 {
            f.operations
                .recorded_step(&f.binding(&worker), Advanced)
                .unwrap();
        }
        worker.exit(1);
        assert_eq!(f.losses.recv().await, Some(false));
    }
    let before = Instant::now();
    let worker = f.worker(11).await;
    assert_eq!(before.elapsed(), Duration::ZERO);
    f.entry.interrupt();
    assert!(worker.interrupted.load(Ordering::SeqCst));
    worker.exit(1);
    assert!(
        matches!(f.ended().await, Ended::Failed(Failure::Failed {message}) if message == "cancelled")
    );
}

#[tokio::test(start_paused = true)]
async fn cancellation_during_backoff_runs_cleanup_and_only_then_starts_retention() {
    let mut f = start(true).await;
    f.worker(1).await.exit(1);
    assert_eq!(f.losses.recv().await, Some(false));
    f.worker(2).await.exit(1);
    assert_eq!(f.losses.recv().await, Some(false));
    assert_eq!(f.entry.run(|run| run.phase), Phase::Waiting);
    let before = Instant::now();
    f.operations.get(&f.id).unwrap().interrupt();
    assert_eq!(f.losses.recv().await, Some(true));
    let cleanup = f.worker(3).await;
    assert_eq!(before.elapsed(), Duration::ZERO);
    assert!(!cleanup.interrupted.load(Ordering::SeqCst));
    tokio::time::advance(ENDED_KEPT_FOR).await;
    assert!(f.operations.runs(&f.id));
    f.operations
        .recorded_step(&f.binding(&cleanup), Finished(failure("cancelled")))
        .unwrap();
    cleanup.exit(0);
    assert!(matches!(f.ended().await, Ended::Failed(_)));
    tokio::time::sleep(ENDED_KEPT_FOR).await;
    tokio::task::yield_now().await;
    assert!(f.operations.get(&f.id).is_none());
}

#[tokio::test]
async fn a_recorded_failure_wins_over_a_transport_error() {
    let mut f = start(false).await;
    let worker = f.worker(1).await;
    let binding = f.binding(&worker);
    let token = worker.token.clone().unwrap();
    let request = f.operations.worker_request(&token).unwrap();
    f.entry
        .worker_report(Some(1), &Report::Ended(failure("transport")))
        .unwrap();
    worker.exit(1);
    while f.operations.caller(&token).is_some() {
        tokio::task::yield_now().await;
    }
    let failure_record = Ended::Failed(Failure::PushFailed {
        message: "rejected".into(),
    });
    f.operations
        .recorded_step(&binding, Finished(failure_record))
        .unwrap();
    drop(request);
    assert!(
        matches!(f.ended().await, Ended::Failed(Failure::PushFailed {message}) if message == "rejected")
    );
    assert!(f.losses.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn a_reply_after_worker_exit_can_advance_recovery_and_reset_the_delay() {
    let mut f = start(false).await;
    f.worker(1).await.exit(1);
    assert_eq!(f.losses.recv().await, Some(false));
    let second = f.worker(2).await;
    let token = second.token.clone().unwrap();
    let request = f.operations.worker_request(&token).unwrap();
    second.exit(1);
    while f.operations.caller(&token).is_some() {
        tokio::task::yield_now().await;
    }
    request.answered(&shoal_protocol::protocol::Body::Ok);
    let before = Instant::now();
    drop(request);
    assert_eq!(f.losses.recv().await, Some(false));
    let third = f.worker(3).await;
    assert_eq!(before.elapsed(), Duration::ZERO);
    f.entry.interrupt();
    third.exit(1);
    assert!(matches!(f.ended().await, Ended::Failed(_)));
}
