use shoal_core::test_support::repository;
use shoal_protocol::progress::{Blocker, ProgressChange, StepState};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::watches::Interest;

use super::Blockers;
use crate::stand_in::Fixture;

#[tokio::test]
async fn a_status_or_step_alone_leaves_admission_asleep_and_a_blocker_wakes_it() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "work".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let mut watch = manager.store.watch_records([Interest::all::<Blockers>()]);
    let set = async |change| {
        (manager.spaces)
            .set_progress(&*manager, &selector, change)
            .await
            .unwrap();
    };

    set(ProgressChange::Status(Some("Reproduced".into()))).await;
    let step = shoal_protocol::progress::PlanStep {
        name: "Fix it".into(),
        state: StepState::Pending,
        key: None,
    };
    set(ProgressChange::Steps(vec![step])).await;
    assert_eq!(watch.drain(), None);
    let pr = "https://github.com/team/app/pull/8".parse().unwrap();
    set(ProgressChange::AddBlocker {
        blocker: Blocker::Pr(pr),
        step: None,
        reason: "Needs it".into(),
    })
    .await;
    assert!(watch.drain().is_some());
}
