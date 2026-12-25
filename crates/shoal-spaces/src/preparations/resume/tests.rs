use std::sync::Arc;

use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::operations::{fake, supervision::worker_id};
use shoal_daemon_base::signals::Signals;
use shoal_protocol::protocol::operations::OperationSpec;
use shoal_protocol::protocol::operations::preparation::{PreparationAction, PreparationEvent};

use crate::preparations::record::PreparationState;
use crate::preparations::steps::tests::{
    attempt, created, prepare, prepare_as, recorded, setup, standing,
};
use crate::scope::Caller;
use crate::stand_in::Fixture;

async fn restart(manager: &Fixture) {
    let next_run = Claims::new(manager.store.clone(), Arc::new(Signals::default()));
    next_run.release_earlier_runs().await.unwrap();
}

#[tokio::test]
async fn a_restart_resumes_a_preparation_at_its_step_with_a_new_worker() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let first = prepare(&manager, &workspace, setup()).await.unwrap();
    let first = attempt(&first, 1).unwrap();
    let begun = PreparationEvent::Begun;
    (manager
        .spaces
        .step_preparation(first.clone(), begun.clone())
        .await)
        .unwrap();
    restart(&manager).await;
    manager.spaces.resume_preparations(&manager.daemon()).await;
    let (state, worker) = standing(&manager, &workspace).unwrap();
    let worker = worker.expect("the resumed preparation has a worker");
    assert_eq!(state, PreparationState::SettingUp);
    let operation = worker_id(&worker).unwrap().0;
    assert_ne!(Some(operation), worker_id(&first).ok().map(|first| first.0));
    assert!(recorded(&manager, &workspace).unwrap().record.resumed);
    // Held, since a fake worker that is dropped ends.
    let started = fake::take(operation);
    let OperationSpec::Prepare { steps, .. } = &started.order.spec else {
        panic!("the new worker carries out another operation");
    };
    assert!(steps.setup);
    let earlier = manager.spaces.step_preparation(first, begun.clone()).await;
    let earlier = format!("{:#}", earlier.unwrap_err());
    assert!(earlier.contains("carries out no preparation"), "{earlier}");
    let repeated = (manager.spaces.step_preparation(worker, begun).await).unwrap();
    assert!(
        matches!(repeated, PreparationAction::SetUp { .. }),
        "{repeated:?}"
    );
}

#[tokio::test]
async fn a_preparation_this_run_carries_out_is_not_resumed() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let operation = prepare(&manager, &workspace, setup()).await.unwrap();
    manager.spaces.resume_preparations(&manager.daemon()).await;
    assert_eq!(
        standing(&manager, &workspace),
        Some((PreparationState::Starting, attempt(&operation, 1)))
    );
}

#[tokio::test]
async fn a_request_takes_over_the_preparation_a_restart_cut_off() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let first = prepare(&manager, &workspace, setup()).await.unwrap();
    let begun = PreparationEvent::Begun;
    let stepping = (manager.spaces).step_preparation(attempt(&first, 1).unwrap(), begun);
    stepping.await.unwrap();
    let cut_off = recorded(&manager, &workspace);
    restart(&manager).await;
    let under_way = super::super::under_way(&manager.store.state(), &workspace.id);
    assert!(under_way.unwrap(), "the setup goes on");
    let again = prepare(&manager, &workspace, setup()).await.unwrap();
    assert_ne!(again, first);
    let resumed = recorded(&manager, &workspace);
    let (cut_off, resumed) = (cut_off.unwrap(), resumed.unwrap());
    assert_eq!(
        (resumed.id, resumed.state, resumed.record.worker),
        (cut_off.id, PreparationState::SettingUp, attempt(&again, 1))
    );
    assert!(resumed.record.resumed && resumed.claim.is_some());
}

#[tokio::test]
async fn a_taken_over_preparation_keeps_the_scope_it_recorded() {
    let manager = Fixture::new().await;
    let workspace = created(&manager).await;
    let first_caller = Caller::of_space(workspace.id.clone());
    let first = (prepare_as(&manager, &workspace, setup(), &first_caller).await).unwrap();
    let begun = PreparationEvent::Begun;
    let stepping = (manager.spaces).step_preparation(attempt(&first, 1).unwrap(), begun);
    stepping.await.unwrap();
    restart(&manager).await;
    let again = prepare(&manager, &workspace, setup()).await.unwrap();
    let started = fake::take(&again);
    let token = started.token.as_ref().expect("the worker has a scope");
    let scope = (manager.spaces.operations.caller(token)).map(|caller| caller.space_id);
    assert_eq!(scope, Some(workspace.id));
}
