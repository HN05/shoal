use super::*;
use crate::daemon::operations::fake;
use crate::protocol::operations::{LaunchRequest, OperationSpec, Preparation, Report, Step};
use shoal_protocol::protocol::operations::preparation::{
    PreparationAction, PreparationEvent, PreparationStep,
};

/// What `reviewer`'s launch waits for, as the queue lists it.
async fn launch_blockers(manager: &Arc<Manager>, reviewer: &SpaceId) -> Vec<String> {
    let entries = manager.agents.queue_entries(&**manager).await.unwrap();
    let mut entries = entries.into_iter();
    let launch = entries.find(|entry| entry.space() == Some(reviewer));
    launch.expect("the reviewer's launch is queued").blockers
}

async fn finish_creation(manager: &Arc<Manager>, reviewer: &SpaceId, worker: fake::Fake) {
    let id = worker.order.id.clone();
    let step = async |event| {
        let stepping = manager.spaces.step_preparation(id.clone(), event);
        stepping.await.unwrap()
    };
    let created = step(PreparationEvent::Begun).await;
    assert!(matches!(created, PreparationAction::Create), "{created:?}");
    assert!(prepared(manager, reviewer).await.setup_skipped);
    assert_eq!(launch_blockers(manager, reviewer).await, ["its setup"]);

    let next = step(PreparationEvent::Done {
        step: PreparationStep::Create,
        agent: None,
    })
    .await;
    assert!(matches!(next, PreparationAction::RunHook), "{next:?}");
    let ended = Report::Step(Step::PostSetupEnded);
    crate::daemon::requests::operations::entries::report(manager, &id, ended, Caller::root())
        .await
        .unwrap();

    let blockers = launch_blockers(manager, reviewer).await;
    assert!(blockers.is_empty(), "{blockers:?}");
}

#[tokio::test]
async fn a_reviewer_waits_only_until_the_preparation_of_the_worktree_it_reads_ends() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    let review = request(manager, &fixture.workspace).await.unwrap();
    let reviewer = &review.reviewer().unwrap().id;
    let worker = fake::take_in(reviewer);
    let OperationSpec::Prepare { steps, .. } = &worker.order.spec else {
        panic!("the reviewer starts with a preparation");
    };
    assert!(steps.post_setup, "the launch needs the end of post-setup");
    finish_creation(manager, reviewer, worker).await;
}

/// Queue the reviewer with the preparation saved by 0.28.13.
async fn old_preparation(manager: &Arc<Manager>, start: ReviewerStart) -> fake::Fake {
    let space = manager.spaces.space_by_id(&start.space).await.unwrap();
    let launch = LaunchRequest::new(start.agent).run_by("claude".into());
    manager
        .agents
        .queue_start_agent(
            &**manager,
            (&space, true),
            launch,
            (None, Default::default()),
        )
        .await
        .unwrap();
    let spec = OperationSpec::Prepare {
        worktree: None,
        workspace: SpaceSelector::id(&start.space),
        steps: Preparation {
            setup: true,
            post_setup: false,
            ..Default::default()
        },
    };
    let operation = manager
        .spaces
        .start_operation(&manager.daemon(), spec, None, Caller::root())
        .await
        .unwrap();
    let worker = fake::take(&operation);
    let begun = manager
        .spaces
        .step_preparation(worker.order.id.clone(), PreparationEvent::Begun)
        .await
        .unwrap();
    assert!(matches!(begun, PreparationAction::Create), "{begun:?}");
    worker
}

#[tokio::test]
async fn a_reviewer_resumed_after_the_startup_scan_reports_its_skipped_setup() {
    let fixture = fixture().await;
    let manager = &fixture.manager;
    commit(&fixture.workspace, "one");
    let requested = asked(manager, &fixture.workspace).await.unwrap();
    let reviewer = &requested.review.reviewer().unwrap().id;
    let _old = old_preparation(manager, requested.start.unwrap()).await;

    shoal_store::test_support::schemas::snapshot_as(&manager.store, "space_operations", 51)
        .await
        .unwrap();
    let reopened = crate::daemon::test_support::overload::restart(manager).await;
    reopened.claims.release_earlier_runs().await.unwrap();
    reopened
        .agents
        .release_skipped_setup_waits(&*reopened)
        .await;
    assert_eq!(launch_blockers(&reopened, reviewer).await, ["its setup"]);
    reopened
        .spaces
        .resume_preparations(&reopened.daemon())
        .await;
    finish_creation(&reopened, reviewer, fake::take_in(reviewer)).await;
}
