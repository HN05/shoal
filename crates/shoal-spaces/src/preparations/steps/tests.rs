use std::time::Duration;

use shoal_daemon_base::operations::fake::{self, Fake};
use shoal_protocol::protocol::operations::preparation::{
    PreparationAction, PreparationEvent, PreparationStep,
};
use shoal_protocol::protocol::operations::{Ended, OperationSpec, Outcome, Preparation};
use shoal_protocol::space_names::SpaceSelector;

use crate::model::Workspace;
use crate::preparations::operation::{self, Preparing};
use crate::preparations::record::PreparationState;
use crate::scope::Caller;
use crate::stand_in::Fixture;

/// A generous guard against a hang; no test waits this long when it passes.
const HANG: Duration = Duration::from_secs(60);

/// A workspace with its worktree, which no preparation runs in.
pub(in crate::preparations) async fn created(manager: &Fixture) -> Workspace {
    let repository = manager.repository("repo").await;
    (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap()
}

pub(in crate::preparations) fn setup() -> Preparation {
    Preparation {
        setup: true,
        ..Default::default()
    }
}

/// Ask for the preparation of `workspace` that takes `steps`, returning
/// the operation that carries it out.
pub(in crate::preparations) async fn prepare(
    manager: &Fixture,
    workspace: &Workspace,
    steps: Preparation,
) -> anyhow::Result<String> {
    prepare_as(manager, workspace, steps, Caller::root()).await
}

pub(in crate::preparations) async fn prepare_as(
    manager: &Fixture,
    workspace: &Workspace,
    steps: Preparation,
    caller: &Caller,
) -> anyhow::Result<String> {
    let spec = OperationSpec::Prepare {
        workspace: SpaceSelector::id(&workspace.id),
        steps,
    };
    (manager.spaces)
        .start_operation(&manager.daemon(), spec, None, caller)
        .await
}

/// The preparation of `workspace`, which has at most one.
pub(in crate::preparations) fn recorded(
    manager: &Fixture,
    workspace: &Workspace,
) -> Option<Preparing> {
    let mut recorded = operation::of_workspace(&manager.store.state(), &workspace.id).unwrap();
    assert!(recorded.len() <= 1, "{recorded:?}");
    recorded.pop()
}

/// The worker attempt `attempt` of the operation `operation`, as the
/// preparation's record names it.
pub(in crate::preparations) fn attempt(operation: &str, attempt: u64) -> Option<String> {
    Some(format!("{operation}/{attempt}"))
}

/// The state and worker the preparation of `workspace` records.
pub(in crate::preparations) fn standing(
    manager: &Fixture,
    workspace: &Workspace,
) -> Option<(PreparationState, Option<String>)> {
    recorded(manager, workspace).map(|preparing| (preparing.state, preparing.record.worker))
}

/// The worker attempt `number` of the operation `operation`, once the
/// operation starts it.
async fn worker(manager: &Fixture, operation: &str, number: u64) -> Fake {
    let entry = manager.spaces.operations.get(operation).unwrap();
    let mut changed = entry.watch();
    let id = attempt(operation, number).unwrap();
    let started = async {
        loop {
            if let Some(worker) = fake::try_take(&id) {
                return worker;
            }
            changed.changed().await.unwrap();
        }
    };
    (tokio::time::timeout(HANG, started).await).expect("the operation started no such worker")
}

async fn step(manager: &Fixture, worker: &Fake, event: PreparationEvent) -> PreparationAction {
    let stepping = (manager.spaces).step_preparation(worker.order.id.clone(), event);
    stepping.await.unwrap()
}

async fn ended(manager: &Fixture, operation: &str) -> Ended {
    let ended = manager.spaces.operations.ended(operation);
    (tokio::time::timeout(HANG, ended).await)
        .expect("the operation went on")
        .expect("the operation is kept")
}

#[tokio::test]
async fn a_preparation_is_recorded_with_its_worker_before_the_worker_takes_a_step() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let operation = prepare(&manager, &workspace, setup()).await.unwrap();
    assert_eq!(
        standing(&manager, &workspace),
        Some((PreparationState::Starting, attempt(&operation, 1)))
    );
    let started = worker(&manager, &operation, 1).await;
    let OperationSpec::Prepare { steps, .. } = &started.order.spec else {
        panic!("the worker carries out another operation");
    };
    assert!(steps.setup);
    let first = step(&manager, &started, PreparationEvent::Begun).await;
    assert!(
        matches!(first, PreparationAction::SetUp { for_agent: false }),
        "{first:?}"
    );
    assert_eq!(
        standing(&manager, &workspace),
        Some((PreparationState::SettingUp, attempt(&operation, 1)))
    );
}

#[tokio::test]
async fn the_daemon_ends_the_operation_with_the_prepared_workspace() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let operation = prepare(&manager, &workspace, setup()).await.unwrap();
    let started = worker(&manager, &operation, 1).await;
    step(&manager, &started, PreparationEvent::Begun).await;
    let done = PreparationEvent::Done {
        step: PreparationStep::SetUp,
        agent: None,
    };
    let end = step(&manager, &started, done).await;
    assert!(matches!(end, PreparationAction::End), "{end:?}");
    assert_eq!(standing(&manager, &workspace), None);
    started.exit(0);
    let Ended::Succeeded(outcome) = ended(&manager, &operation).await else {
        panic!("the preparation failed");
    };
    let Outcome::Prepared(prepared) = *outcome else {
        panic!("the operation ended as another kind's");
    };
    assert_eq!(prepared.workspace.id, workspace.id);
}

#[tokio::test]
async fn a_lost_worker_is_replaced_at_its_step_under_the_same_operation() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let operation = prepare(&manager, &workspace, setup()).await.unwrap();
    let first = worker(&manager, &operation, 1).await;
    step(&manager, &first, PreparationEvent::Begun).await;
    let lost = first.order.id.clone();
    first.exit(1);
    let second = worker(&manager, &operation, 2).await;
    assert_eq!(
        standing(&manager, &workspace),
        Some((PreparationState::SettingUp, attempt(&operation, 2)))
    );
    assert!(manager.spaces.operations.runs(&operation));
    let stale = (manager.spaces).step_preparation(lost.clone(), PreparationEvent::Begun);
    let stale = format!("{:#}", stale.await.unwrap_err());
    assert!(stale.contains(&lost), "{stale}");
    let repeated = step(&manager, &second, PreparationEvent::Begun).await;
    assert!(
        matches!(repeated, PreparationAction::SetUp { .. }),
        "{repeated:?}"
    );
    let covered = prepare(&manager, &workspace, setup()).await;
    assert_eq!(covered.unwrap(), operation, "callers follow one operation");
}

#[tokio::test]
async fn a_cancelled_preparation_ends_failed_once_its_worker_is_lost() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let operation = prepare(&manager, &workspace, setup()).await.unwrap();
    let first = worker(&manager, &operation, 1).await;
    step(&manager, &first, PreparationEvent::Begun).await;
    let interrupts = manager.spaces.cancel_preparation(&operation).await.unwrap();
    assert_eq!(interrupts, Some(true));
    manager
        .spaces
        .operations
        .get(&operation)
        .unwrap()
        .interrupt();
    first.exit(1);
    let Ended::Failed(failure) = ended(&manager, &operation).await else {
        panic!("the cancelled preparation went on to its end");
    };
    let message = failure.message().unwrap_or_default();
    assert!(message.contains("cancelled"), "{message}");
    assert_eq!(standing(&manager, &workspace), None);
    assert!(fake::try_take(&attempt(&operation, 2).unwrap()).is_none());
}

#[tokio::test]
async fn a_request_follows_the_preparation_that_covers_it_and_another_gets_its_own() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let operation = prepare(&manager, &workspace, setup()).await.unwrap();
    let covered = prepare(&manager, &workspace, Preparation::default()).await;
    assert_eq!(covered.unwrap(), operation);
    let linking = Preparation {
        pr: Some("7".parse().unwrap()),
        ..setup()
    };
    let own = prepare(&manager, &workspace, linking).await.unwrap();
    assert_ne!(own, operation);
    let recorded = operation::of_workspace(&manager.store.state(), &workspace.id).unwrap();
    let mut workers: Vec<_> = (recorded.into_iter())
        .map(|preparing| preparing.record.worker)
        .collect();
    workers.sort();
    let mut expected = [attempt(&operation, 1), attempt(&own, 1)];
    expected.sort();
    assert_eq!(workers, expected);
}

#[tokio::test]
async fn a_worker_that_does_not_start_leaves_no_preparation() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    manager.spaces.operations.fail_next_start();
    let failed = prepare(&manager, &workspace, setup()).await.unwrap_err();
    assert!(
        format!("{failed:#}").contains("failed to start"),
        "{failed:#}"
    );
    assert_eq!(standing(&manager, &workspace), None);
}

#[tokio::test]
async fn a_cancel_is_recorded_for_the_operation_of_a_preparation_alone() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let operation = prepare(&manager, &workspace, setup()).await.unwrap();
    let unknown = manager.spaces.cancel_preparation("another").await.unwrap();
    assert_eq!(unknown, None);
    let interrupts = manager.spaces.cancel_preparation(&operation).await.unwrap();
    assert_eq!(interrupts, Some(true));
    assert!(recorded(&manager, &workspace).unwrap().record.cancelled);
}
