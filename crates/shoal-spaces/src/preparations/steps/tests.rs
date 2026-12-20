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
        worktree: None,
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

/// A second workspace with `access`, held, to the worktree of `workspace`.
async fn reaching(
    manager: &Fixture,
    workspace: &Workspace,
    access: crate::model::Access,
) -> Workspace {
    let repository = workspace.repository_id().clone();
    let other = (manager.create_workspace(&repository, "other".into(), None, None, None))
        .await
        .unwrap();
    let (space, worktree) = (other.id.clone(), workspace.repository.worktree.id.clone());
    (manager.store)
        .write(move |tx| {
            let hold = access == crate::model::Access::Write;
            crate::accesses::records::grant(tx, &space, &worktree, access, hold);
            Ok(())
        })
        .await
        .unwrap();
    other
}

/// Ask `space` to prepare the worktree of `workspace` with `steps`.
async fn prepare_reached(
    manager: &Fixture,
    space: &Workspace,
    workspace: &Workspace,
    steps: Preparation,
) -> anyhow::Result<String> {
    let spec = OperationSpec::Prepare {
        worktree: Some(workspace.repository.worktree.id.clone()),
        workspace: SpaceSelector::id(&space.id),
        steps,
    };
    (manager.spaces)
        .start_operation(&manager.daemon(), spec, None, Caller::root())
        .await
}

#[tokio::test]
async fn a_worktree_its_space_writes_is_prepared_by_a_worker_that_names_it() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let other = reaching(&manager, &workspace, crate::model::Access::Write).await;

    let operation = prepare_reached(&manager, &other, &workspace, setup())
        .await
        .unwrap();

    let worktree = &workspace.repository.worktree.id;
    let preparing = recorded(&manager, &other).expect("the space records the preparation");
    assert_eq!(preparing.record.worktree.as_ref(), Some(worktree));
    let started = worker(&manager, &operation, 1).await;
    let OperationSpec::Prepare {
        workspace: space,
        worktree: named,
        ..
    } = &started.order.spec
    else {
        panic!("the worker carries out another operation");
    };
    assert_eq!(
        (space, named.as_ref()),
        (&SpaceSelector::id(&other.id), Some(worktree))
    );
    let first = step(&manager, &started, PreparationEvent::Begun).await;
    assert!(
        matches!(first, PreparationAction::SetUp { .. }),
        "{first:?}"
    );
}

#[tokio::test]
async fn a_worktree_its_space_only_reads_is_not_prepared() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let other = reaching(&manager, &workspace, crate::model::Access::Read).await;

    let refused = prepare_reached(&manager, &other, &workspace, setup()).await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("does not write worktree"), "{error}");
    assert!(recorded(&manager, &other).is_none());
}

#[tokio::test]
async fn a_worktree_its_space_holds_takes_no_agent() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let other = reaching(&manager, &workspace, crate::model::Access::Write).await;
    let steps = Preparation {
        pr: Some("https://forge.example/team/repo/pulls/4".parse().unwrap()),
        ..setup()
    };

    let refused = prepare_reached(&manager, &other, &workspace, steps).await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("takes no agent or PR"), "{error}");
    assert!(recorded(&manager, &other).is_none());
}

#[tokio::test]
async fn a_chat_s_preparation_of_a_worktree_it_writes_ends_with_that_worktree() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let workspace = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let chat = manager.chat("talk", "chat", Some(&repository), None).await;
    let (space, worktree) = (chat.id.clone(), workspace.repository.worktree.id.clone());
    (manager.store)
        .write(move |tx| {
            crate::accesses::records::grant(
                tx,
                &space,
                &worktree,
                crate::model::Access::Write,
                true,
            );
            Ok(())
        })
        .await
        .unwrap();
    let spec = OperationSpec::Prepare {
        worktree: Some(workspace.repository.worktree.id.clone()),
        workspace: SpaceSelector::id(&chat.id),
        steps: setup(),
    };
    let operation = (manager.spaces)
        .start_operation(&manager.daemon(), spec, None, Caller::root())
        .await
        .unwrap();
    let started = worker(&manager, &operation, 1).await;
    step(&manager, &started, PreparationEvent::Begun).await;
    let held = manager.spaces.prepares_held_worktree(&operation);
    let done = PreparationEvent::Done {
        step: PreparationStep::SetUp,
        agent: None,
    };

    let end = step(&manager, &started, done).await;

    assert!(held, "the preparation is of a held worktree");
    assert!(matches!(end, PreparationAction::End), "{end:?}");
    started.exit(0);
    let Ended::Succeeded(outcome) = ended(&manager, &operation).await else {
        panic!("the preparation failed");
    };
    let Outcome::Prepared(prepared) = *outcome else {
        panic!("the operation ended with another outcome");
    };
    let prepared = &prepared.workspace;
    assert_eq!(
        (&prepared.id, &prepared.repository.worktree.id),
        (&chat.id, &workspace.repository.worktree.id)
    );
    assert!(!manager.spaces.prepares_held_worktree(&operation));
}

#[tokio::test]
async fn a_preparation_naming_the_worktree_its_space_works_in_is_refused() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;

    let refused = prepare_reached(&manager, &workspace, &workspace, setup()).await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("without naming a worktree"), "{error}");
    assert!(recorded(&manager, &workspace).is_none());
}

#[tokio::test]
async fn a_held_worktree_is_set_up_naming_it_and_a_worked_one_without() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let other = reaching(&manager, &workspace, crate::model::Access::Write).await;
    let selector =
        shoal_protocol::model::WorktreeSelector::Id(workspace.repository.worktree.id.clone());
    let found = manager.spaces.selected_worktree(&selector).unwrap();

    let held = manager
        .spaces
        .worktree_setup(&found, Some(&other.id))
        .await
        .unwrap();
    let worked = manager.spaces.worktree_setup(&found, None).await.unwrap();

    let named = |setup: &shoal_protocol::model::WorktreeSetup| {
        (setup.workspace.id.clone(), setup.worktree.clone())
    };
    let worktree = Some(workspace.repository.worktree.id.clone());
    assert_eq!(
        (named(&held), named(&worked)),
        ((other.id.clone(), worktree), (workspace.id.clone(), None))
    );
}
