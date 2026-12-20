use std::{path::PathBuf, sync::Arc};

use shoal_core::test_support::{commit, git};
use shoal_daemon_base::{
    callers::Caller,
    claims::{ClaimKind, Wanted},
    operations::{
        WorkerRequest,
        fake::{self, Fake},
    },
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    approvals::{PR, PullSpecification, Specification, Target},
    links::{
        OpenOutcome, Proposed,
        revert::{RevertAction, RevertEvent, RevertOutcome, RevertStep},
    },
    protocol::{
        Body,
        operations::{Ended, Failure, StartedWorkspace},
    },
};
use shoal_store::operations::OperationId;

use crate::{
    Links,
    revert::{
        operation,
        record::RevertRecord,
        tests::{forge_revert, git_revert, opened},
    },
    stand_in::{StandIn, fixture::Fixture},
};

struct Running {
    links: Arc<Links>,
    daemon: Arc<StandIn>,
    id: OperationId,
    operation: String,
    files: PathBuf,
    _root: tempfile::TempDir,
}

impl Running {
    async fn start(record: RevertRecord, created: bool) -> Self {
        let mut f = Fixture::new("").await;
        f.workspace("work", "topic").await;
        if created {
            f.workspace("revert-4", "revert-4").await;
        }
        Self::start_in(f, record).await
    }

    async fn start_in(f: Fixture, mut record: RevertRecord) -> Self {
        let files = f.root.path().join("copies");
        std::fs::create_dir(&files).unwrap();
        record.files = Some(files.clone());
        let links = f.links;
        links.operations.fake_workers();
        let daemon = Arc::new(f.daemon);
        let operation = links
            .record_revert(
                daemon.clone(),
                daemon.workspaces[0].repository_id(),
                record,
                (None, Caller::root()),
            )
            .await
            .unwrap();
        let id = operation::of_operation(&f.store.state(), &operation)
            .unwrap()
            .unwrap()
            .id;
        Self {
            links,
            daemon,
            operation,
            id,
            files,
            _root: f.root,
        }
    }

    async fn worker(&self, attempt: u64) -> Fake {
        let entry = self.links.operations.get(&self.operation).unwrap();
        let mut changed = entry.watch();
        let id = format!("{}/{attempt}", self.operation);
        loop {
            if let Some(worker) = fake::try_take(&id) {
                assert!(entry.running());
                assert!(self.files.exists());
                return worker;
            }
            changed.changed().await.unwrap();
        }
    }

    fn request(&self, worker: &Fake) -> WorkerRequest {
        self.links
            .operations
            .worker_request(worker.token.as_ref().unwrap())
            .unwrap()
    }

    async fn step(&self, worker: &Fake, event: RevertEvent) -> RevertAction {
        self.links
            .step_revert(&*self.daemon, self.id, worker.order.id.clone(), event)
            .await
            .unwrap()
    }

    async fn prepare(&self) -> (Fake, Body) {
        let workspace = self.daemon.workspaces[1].clone();
        let subject = "preparation:of-the-revert".to_owned();
        let wanted = Wanted::exclusive(ClaimKind::OperationStep, [subject]);
        let claimed = (self.links.claims).try_take_recorded(wanted, |_, _| Ok(Some(())));
        let (claim, ()) = claimed.await.unwrap().unwrap();
        let recording = self.links.operations.record_preparation(
            (workspace.id.clone(), None),
            Default::default(),
            OperationId::from(1),
            claim,
            Caller::root(),
        );
        let (id, _claim) = recording.await.unwrap().start(None).await.unwrap();
        let worker = fake::take(&id);
        let body = Body::WorkspaceStarted(StartedWorkspace {
            operation: Some(id),
            workspace: Box::new(workspace),
            reused: false,
            entry: None,
            warnings: vec![],
        });
        (worker, body)
    }

    async fn fail_step(&self, worker: &Fake, step: RevertStep, message: &str) {
        self.step(
            worker,
            RevertEvent::Failed {
                step,
                message: message.into(),
            },
        )
        .await;
    }

    async fn opening(&self, worker: &Fake) {
        let workspace = self.daemon.workspaces[1].id.clone();
        self.step(worker, RevertEvent::Created { workspace }).await;
        self.step(
            worker,
            RevertEvent::Prepared {
                start: "a".repeat(40).into(),
            },
        )
        .await;
        let action = self.step(worker, RevertEvent::Reverted).await;
        assert!(matches!(action, RevertAction::Open { .. }), "{action:?}");
    }

    async fn end(&self) -> Ended {
        let end = self.links.operations.ended(&self.operation).await.unwrap();
        assert!(
            operation::recorded(&self.links.store.state(), self.id)
                .unwrap()
                .is_none()
        );
        assert!(!self.files.exists());
        end
    }

    async fn success(&self) -> Box<RevertOutcome> {
        let end = self.end().await;
        let Ended::Succeeded(result) = end else {
            panic!("{end:?}")
        };
        Box::<RevertOutcome>::try_from(*result).unwrap()
    }

    async fn cancel(&self) {
        assert_eq!(
            self.links.cancel_revert(&self.operation).await.unwrap(),
            Some(true)
        );
        self.links
            .operations
            .get(&self.operation)
            .unwrap()
            .interrupt();
    }

    async fn failure(&self) -> String {
        let Ended::Failed(Failure::Failed { message }) = self.end().await else {
            panic!("expected a failed revert")
        };
        message
    }
}

#[tokio::test]
async fn loss_while_asking_the_forge_ends_the_call_without_a_second_request() {
    let run = Running::start(forge_revert(), false).await;
    let worker = run.worker(1).await;
    let action = run.step(&worker, RevertEvent::Begun).await;
    assert!(matches!(action, RevertAction::Ask { .. }), "{action:?}");
    run.request(&worker).answered(&Body::Opened(opened()));
    worker.exit(1);
    let message = run.failure().await;
    assert!(
        message.contains("Check the forge") && !message.contains("restart"),
        "{message}"
    );
}

#[tokio::test]
async fn a_terminal_report_survives_loss_before_the_worker_relays_it() {
    let run = Running::start(forge_revert(), false).await;
    let worker = run.worker(1).await;
    let action = run
        .step(&worker, RevertEvent::Opened { outcome: opened() })
        .await;
    assert!(matches!(action, RevertAction::End), "{action:?}");
    worker.exit(1);
    let result = run.success().await;
    assert!(
        matches!(result.outcome, Some(OpenOutcome::Opened(ref pr)) if pr.item.number == 9),
        "{result:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn repeated_loss_before_a_report_accepts_cancellation_by_the_original_id() {
    let run = Running::start(git_revert(), false).await;
    run.worker(1).await.exit(1);
    let second = run.worker(2).await;
    let old = second.order.id.clone();
    second.exit(1);
    let third = run.worker(3).await;
    assert!(
        run.links
            .step_revert(&*run.daemon, run.id, old, RevertEvent::Begun)
            .await
            .is_err()
    );
    run.cancel().await;
    third.exit(1);
    let message = run.failure().await;
    assert!(message.contains("cancelled"), "{message}");
}

#[tokio::test]
async fn replacements_follow_the_same_preparation_until_cancellation() {
    let run = Running::start(git_revert(), true).await;
    let first = run.worker(1).await;
    let workspace = run.daemon.workspaces[1].clone();
    let (setup, started) = run.prepare().await;
    let preparation = setup.order.id.clone();
    let request = run.request(&first);
    first.exit(1);
    request.answered(&started);
    drop(request);
    let second = run.worker(2).await;
    let next = run.step(&second, RevertEvent::Begun).await;
    assert!(
        matches!(&next, RevertAction::Prepare { workspace: id, operation: Some(op) }
        if *id == workspace.id && op == &preparation),
        "{next:?}"
    );
    second.exit(1);
    let third = run.worker(3).await;
    let next = run.step(&third, RevertEvent::Begun).await;
    assert!(
        matches!(&next, RevertAction::Prepare { operation: Some(op), .. } if op == &preparation),
        "{next:?}"
    );
    setup.exit(0);
    run.step(
        &third,
        RevertEvent::Prepared {
            start: "a".repeat(40).into(),
        },
    )
    .await;
    run.cancel().await;
    third.exit(1);
    let fourth = run.worker(4).await;
    let action = run.step(&fourth, RevertEvent::Begun).await;
    assert!(matches!(action, RevertAction::Remove { .. }), "{action:?}");
    run.step(&fourth, RevertEvent::Removed).await;
    fourth.exit(0);
    let message = run.failure().await;
    assert!(message.contains("cancelled"), "{message}");
}

#[tokio::test]
async fn loss_after_the_git_commit_reuses_the_same_commit() {
    let mut f = Fixture::new("").await;
    std::fs::write(f.checkout.join("tracked"), "merged\n").unwrap();
    commit(&f.checkout, "tracked");
    f.workspace("work", "topic").await;
    let workspace = f.workspace("revert-4", "revert-4").await;
    let head = || {
        git(&workspace.path, &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    };
    let mut record = git_revert();
    let facts = &mut record.git.as_mut().unwrap().merged;
    facts.merge_commit = head().into();
    facts.head = facts.merge_commit.clone();
    facts.commits = vec![facts.head.clone()];
    let run = Running::start_in(f, record).await;
    let first = run.worker(1).await;
    run.step(
        &first,
        RevertEvent::Created {
            workspace: workspace.id.clone(),
        },
    )
    .await;
    let prepared = RevertEvent::Prepared {
        start: head().into(),
    };
    apply_revert(&workspace.path, run.step(&first, prepared).await).await;
    let reverted = head();
    first.exit(1);
    let second = run.worker(2).await;
    let action = run.step(&second, RevertEvent::Begun).await;
    apply_revert(&workspace.path, action).await;
    assert_eq!(head(), reverted);
    run.step(&second, RevertEvent::Reverted).await;
    run.fail_step(&second, RevertStep::Open, "push failed")
        .await;
    second.exit(0);
    let message = run.failure().await;
    assert!(message.contains("keeps the revert commit"), "{message}");
}

async fn apply_revert(path: &std::path::Path, action: RevertAction) {
    use shoal_git::revert::{Merge, Reverted, Reverting, revert};
    let RevertAction::Revert {
        merged,
        message,
        start,
        ..
    } = action
    else {
        panic!("{action:?}");
    };
    let reverting = Reverting {
        merge: &Merge::Commits(merged.commits),
        message: &message,
        start: &start,
    };
    let result = revert(path, &reverting, &Default::default()).await.unwrap();
    assert_eq!(result, Reverted::Committed);
}

#[tokio::test]
async fn loss_during_removal_keeps_the_setup_failure() {
    let run = Running::start(git_revert(), true).await;
    let first = run.worker(1).await;
    run.step(
        &first,
        RevertEvent::Created {
            workspace: "revert-4".into(),
        },
    )
    .await;
    run.fail_step(&first, RevertStep::Prepare, "setup failed")
        .await;
    first.exit(1);
    let second = run.worker(2).await;
    let next = run.step(&second, RevertEvent::Begun).await;
    assert!(matches!(next, RevertAction::Remove { .. }), "{next:?}");
    run.step(&second, RevertEvent::Removed).await;
    second.exit(0);
    assert_eq!(run.failure().await, "setup failed");
}

#[tokio::test]
async fn a_lost_opening_reply_finishes_the_workspace_and_returns_the_original_pr() {
    let run = Running::start(git_revert(), true).await;
    let worker = run.worker(1).await;
    run.opening(&worker).await;
    let request = run.request(&worker);
    worker.exit(1);
    request.answered(&Body::Opened(opened()));
    drop(request);
    assert_eq!(
        run.links.cancel_revert(&run.operation).await.unwrap(),
        Some(false)
    );
    let replacement = run.worker(2).await;
    let next = run.step(&replacement, RevertEvent::Begun).await;
    assert!(matches!(next, RevertAction::Finish { .. }), "{next:?}");
    run.step(&replacement, RevertEvent::Finished).await;
    replacement.exit(0);
    let result = run.success().await;
    assert!(
        matches!(result.outcome, Some(OpenOutcome::Opened(ref pr)) if pr.created && pr.item.number == 9),
        "{result:?}"
    );
    assert_eq!(result.workspace.unwrap().id, SpaceId::from("revert-4"));
}

#[tokio::test]
async fn a_replacement_that_only_marks_done_returns_the_proposal_and_warning() {
    let run = Running::start(git_revert(), true).await;
    let first = run.worker(1).await;
    run.opening(&first).await;
    let pull = PullSpecification {
        pull: Box::default(),
        commit: "a".repeat(40).into(),
        branch: "revert-4".into(),
        agent: None,
        follow_up: None,
        push: None,
    };
    let request = crate::proposals::proposal(
        &"revert-4".into(),
        Target::PrOpen,
        PR,
        Specification::Pull(pull),
    );
    let outcome = OpenOutcome::Proposed(Proposed {
        proposed: Box::new(request.clone()),
    });
    run.step(&first, RevertEvent::Opened { outcome }).await;
    first.exit(1);
    let second = run.worker(2).await;
    let next = run.step(&second, RevertEvent::Begun).await;
    assert!(matches!(next, RevertAction::Finish { .. }), "{next:?}");
    run.fail_step(&second, RevertStep::Finish, "busy").await;
    second.exit(0);
    let result = run.success().await;
    let Some(OpenOutcome::Proposed(ref kept)) = result.outcome else {
        panic!("expected a proposal")
    };
    assert_eq!(*kept.proposed, request);
    assert!(
        result.warning.as_deref().unwrap().contains("busy"),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_cancel_after_creation_waits_for_setup_before_removing_the_workspace() {
    let run = Running::start(git_revert(), true).await;
    let first = run.worker(1).await;
    let (setup, started) = run.prepare().await;
    run.request(&first).answered(&started);
    run.cancel().await;
    first.exit(1);
    let second = run.worker(2).await;
    let preparation = run.links.operations.get(&setup.order.id).unwrap();
    let mut changed = preparation.watch();
    let action = {
        let remove = run.step(&second, RevertEvent::Begun);
        tokio::pin!(remove);
        tokio::select! {
            next = &mut remove => panic!("removal raced setup: {next:?}"),
            result = changed.changed() => result.unwrap(),
        }
        assert!(setup.interrupted.load(std::sync::atomic::Ordering::SeqCst));
        setup.exit(1);
        remove.await
    };
    assert!(matches!(action, RevertAction::Remove { .. }), "{action:?}");
    run.step(&second, RevertEvent::Removed).await;
    second.exit(0);
    let message = run.failure().await;
    assert!(message.contains("cancelled"), "{message}");
}

#[tokio::test]
async fn a_git_revert_finishes_on_the_first_worker() {
    let run = Running::start(git_revert(), true).await;
    let first = run.worker(1).await;
    run.opening(&first).await;
    let next = run
        .step(&first, RevertEvent::Opened { outcome: opened() })
        .await;
    assert!(matches!(next, RevertAction::Finish { .. }), "{next:?}");
    let end = run.step(&first, RevertEvent::Finished).await;
    assert!(matches!(end, RevertAction::End), "{end:?}");
    first.exit(0);
    let result = run.success().await;
    assert!(result.warning.is_none(), "{result:?}");
    assert!(
        matches!(result.outcome, Some(OpenOutcome::Opened(ref pr)) if pr.item.number == 9),
        "{result:?}"
    );
}
