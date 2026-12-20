use std::sync::Arc;

use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::operations::supervision::{Binding, worker_id};
use shoal_daemon_base::signals::Signals;
use shoal_protocol::protocol::operations::OperationSpec;
use shoal_protocol::protocol::operations::unmerge::UnmergeStepped;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::CommitId;
use shoal_store::operations::OperationId;

use crate::model::Workspace;
use crate::scope::Caller;
use crate::unmerges::decide::Event;
use crate::unmerges::operation::{self, Unmerging};
use crate::unmerges::record::UnmergeState;
use crate::unmerges::tests::{ended, outcome, worker};
use crate::workspace::merge::unmerge::tests::Fixture;

/// A fixture whose workspace `worker` merged into `main`, with the commit
/// `main` stood at before.
async fn merged() -> (Fixture, Workspace, String) {
    let f = Fixture::new().await;
    let workspace = f.add("worker", "feature").await;
    let before = f.main();
    f.merge("worker").await;
    (f, workspace, before)
}

async fn start(f: &Fixture, workspace: &Workspace) -> String {
    let spec = OperationSpec::Unmerge {
        workspace: SpaceSelector::id(&workspace.id),
    };
    let daemon = f.manager.daemon();
    let starting = (f.manager.spaces).start_operation(&daemon, spec, None, Caller::root());
    starting.await.unwrap()
}

/// The unmerge of `workspace`, which has at most one.
fn recorded(f: &Fixture, workspace: &Workspace) -> Option<Unmerging> {
    let mut unmerges = operation::all(&f.manager.store.state()).unwrap();
    unmerges.retain(|unmerging| unmerging.workspace == workspace.id);
    assert!(unmerges.len() <= 1, "{unmerges:?}");
    unmerges.pop()
}

fn standing(f: &Fixture, workspace: &Workspace) -> Option<(UnmergeState, Option<String>)> {
    recorded(f, workspace).map(|unmerging| (unmerging.state, unmerging.record.worker))
}

async fn step(f: &Fixture, worker: &str) -> anyhow::Result<UnmergeStepped> {
    (f.manager.spaces)
        .step_unmerge(&*f.manager.daemon(), worker)
        .await
}

/// Record that the worker `worker` asked for the step of the unmerge `id`,
/// whose effect never follows, as when the step is cut off.
async fn ask_only(f: &Fixture, id: OperationId, worker: &str) {
    let unmerging = operation::recorded(&f.manager.store.state(), id)
        .unwrap()
        .unwrap();
    let binding = Binding {
        claim: unmerging.claim.unwrap(),
        worker: worker.to_owned(),
    };
    (f.manager.store)
        .write(move |tx| operation::step(tx, id, &binding, &Event::Take).map(drop))
        .await
        .unwrap();
}

fn move_main(f: &Fixture, commit: &str) {
    shoal_core::test_support::git(&f.repo, &["reset", "-q", "--hard", commit]);
}

#[tokio::test]
async fn an_unmerge_is_recorded_with_its_worker_before_any_step() {
    let (f, workspace, _) = merged().await;
    let operation = start(&f, &workspace).await;
    assert_eq!(
        standing(&f, &workspace),
        Some((UnmergeState::Starting, Some(format!("{operation}/1"))))
    );
}

#[tokio::test]
async fn a_lost_worker_is_replaced_at_its_step_and_the_branch_moves_once() {
    let (f, workspace, before) = merged().await;
    let operation = start(&f, &workspace).await;
    let first = worker(&f.manager, &operation, 1).await;
    let lost = first.order.id.clone();
    assert_eq!(step(&f, &lost).await.unwrap(), UnmergeStepped::GoesOn);
    assert_eq!(f.main(), before);
    first.exit(1);
    let second = worker(&f.manager, &operation, 2).await;
    assert_eq!(
        standing(&f, &workspace),
        Some((UnmergeState::Finishing, Some(second.order.id.clone())))
    );
    let stale = format!("{:#}", step(&f, &lost).await.unwrap_err());
    assert!(stale.contains(&lost), "{stale}");
    assert_eq!(
        step(&f, &second.order.id).await.unwrap(),
        UnmergeStepped::Ended
    );
    second.exit(0);
    let unmerged = outcome(ended(&f.manager, &operation).await).unwrap();
    assert_eq!(unmerged.commit.as_str(), before);
    assert_eq!(f.main(), before);
    assert!(
        f.manager
            .spaces
            .recorded_local_merges()
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_move_cut_off_after_its_effect_repeats_to_rewrite_the_records() {
    let (f, workspace, before) = merged().await;
    let operation = start(&f, &workspace).await;
    let id = recorded(&f, &workspace).unwrap().id;
    let first = worker(&f.manager, &operation, 1).await;
    ask_only(&f, id, &first.order.id).await;
    assert_eq!(standing(&f, &workspace).unwrap().0, UnmergeState::Moving);
    move_main(&f, &before);
    first.exit(1);
    let second = worker(&f.manager, &operation, 2).await;
    assert_eq!(standing(&f, &workspace).unwrap().0, UnmergeState::Moving);
    let mut stepped = step(&f, &second.order.id).await.unwrap();
    assert!(
        f.manager
            .spaces
            .recorded_local_merges()
            .await
            .unwrap()
            .is_empty()
    );
    while stepped == UnmergeStepped::GoesOn {
        stepped = step(&f, &second.order.id).await.unwrap();
    }
    second.exit(0);
    let unmerged = outcome(ended(&f.manager, &operation).await).unwrap();
    assert_eq!(unmerged.commit.as_str(), before);
}

#[tokio::test]
async fn a_move_cut_off_after_another_change_leaves_main_as_it_is() {
    let (f, workspace, _) = merged().await;
    let operation = start(&f, &workspace).await;
    let id = recorded(&f, &workspace).unwrap().id;
    let first = worker(&f.manager, &operation, 1).await;
    ask_only(&f, id, &first.order.id).await;
    std::fs::write(f.repo.join("later"), "made meanwhile\n").unwrap();
    shoal_core::test_support::commit(&f.repo, "later");
    let main = f.main();
    first.exit(1);
    let error = outcome(ended(&f.manager, &operation).await).unwrap_err();
    assert!(format!("{error:#}").contains("main changed"), "{error:#}");
    assert_eq!(f.main(), main);
    assert_eq!(recorded(&f, &workspace).map(|unmerging| unmerging.id), None);
}

#[tokio::test]
async fn a_cancel_before_the_move_ends_the_unmerge_with_nothing_changed() {
    let (f, workspace, _) = merged().await;
    let result = f.main();
    let operation = start(&f, &workspace).await;
    let interrupts = f.manager.spaces.cancel_unmerge(&operation).await.unwrap();
    assert_eq!(interrupts, Some(true));
    let first = worker(&f.manager, &operation, 1).await;
    assert_eq!(
        step(&f, &first.order.id).await.unwrap(),
        UnmergeStepped::Ended
    );
    first.exit(0);
    let error = outcome(ended(&f.manager, &operation).await).unwrap_err();
    assert!(format!("{error:#}").contains("cancelled"), "{error:#}");
    assert_eq!(f.main(), result);
}

#[tokio::test]
async fn a_cancel_once_main_moved_lets_the_unmerge_finish() {
    let (f, workspace, before) = merged().await;
    let operation = start(&f, &workspace).await;
    let first = worker(&f.manager, &operation, 1).await;
    step(&f, &first.order.id).await.unwrap();
    let interrupts = f.manager.spaces.cancel_unmerge(&operation).await.unwrap();
    assert_eq!(interrupts, Some(false));
    assert_eq!(
        step(&f, &first.order.id).await.unwrap(),
        UnmergeStepped::Ended
    );
    first.exit(0);
    let unmerged = outcome(ended(&f.manager, &operation).await).unwrap();
    assert_eq!(unmerged.commit.as_str(), before);
}

#[tokio::test]
async fn a_restart_resumes_the_unmerge_from_where_main_stands() {
    let (f, workspace, before) = merged().await;
    let operation = start(&f, &workspace).await;
    let id = recorded(&f, &workspace).unwrap().id;
    let first = worker(&f.manager, &operation, 1).await;
    ask_only(&f, id, &first.order.id).await;
    move_main(&f, &before);
    let next_run = Claims::new(f.manager.store.clone(), Arc::new(Signals::default()));
    next_run.release_earlier_runs().await.unwrap();
    f.manager.spaces.resume_unmerges(&f.manager.daemon()).await;
    let resumed = recorded(&f, &workspace).unwrap();
    assert_eq!(resumed.state, UnmergeState::Moving);
    assert!(resumed.record.resumed);
    let worker = resumed.record.worker.unwrap();
    let resumed_operation = worker_id(&worker).unwrap().0.to_owned();
    assert_ne!(resumed_operation, operation);
    // Held, since a fake worker that is dropped ends.
    let _started = shoal_daemon_base::operations::fake::take(&resumed_operation);
    assert_eq!(step(&f, &worker).await.unwrap(), UnmergeStepped::GoesOn);
    assert_eq!(step(&f, &worker).await.unwrap(), UnmergeStepped::Ended);
    assert_eq!(f.main(), before);
    assert!(
        f.manager
            .spaces
            .recorded_local_merges()
            .await
            .unwrap()
            .is_empty()
    );
    let main: CommitId = before.as_str().into();
    assert_eq!(resumed.record.target, Some(main));
}

#[tokio::test]
async fn a_move_whose_effect_came_first_reports_it_took_effect() {
    let (f, workspace, before) = merged().await;
    let operation = start(&f, &workspace).await;
    let id = recorded(&f, &workspace).unwrap().id;
    let first = worker(&f.manager, &operation, 1).await;
    ask_only(&f, id, &first.order.id).await;
    move_main(&f, &before);
    assert_eq!(
        step(&f, &first.order.id).await.unwrap(),
        UnmergeStepped::GoesOn
    );
    assert_eq!(standing(&f, &workspace).unwrap().0, UnmergeState::Finishing);
    assert_eq!(
        step(&f, &first.order.id).await.unwrap(),
        UnmergeStepped::Ended
    );
    first.exit(0);
    let unmerged = outcome(ended(&f.manager, &operation).await).unwrap();
    assert_eq!(unmerged.commit.as_str(), before);
}

#[tokio::test]
async fn a_merge_between_the_move_and_the_last_step_keeps_every_record() {
    let f = Fixture::new().await;
    let first = f.add("first", "first").await;
    f.add("second", "second").await;
    f.add("third", "third").await;
    f.merge("first").await;
    f.merge("second").await;
    let operation = start(&f, &first).await;
    let worker = worker(&f.manager, &operation, 1).await;
    step(&f, &worker.order.id).await.unwrap();
    step(&f, &worker.order.id).await.unwrap();
    assert_eq!(standing(&f, &first).unwrap().0, UnmergeState::Finishing);
    f.merge("third").await;
    assert_eq!(
        step(&f, &worker.order.id).await.unwrap(),
        UnmergeStepped::Ended
    );
    worker.exit(0);
    outcome(ended(&f.manager, &operation).await).unwrap();
    let merges = f.manager.spaces.recorded_local_merges().await.unwrap();
    let branches: Vec<_> = (merges.iter())
        .map(|recorded| recorded.merge.branch.to_string())
        .collect();
    assert_eq!(branches, ["second", "third"]);
}
