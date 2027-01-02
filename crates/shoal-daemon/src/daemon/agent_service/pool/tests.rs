use shoal_protocol::launches::Launch;

use super::*;
use crate::daemon::test_support::{configure, manager, repository};

/// A start pooled on an issue labelled `hotfix`, which names no mode.
fn labelled_start() -> PooledTask {
    let mut task = shoal_protocol::test_support::pooled_task("start", 4, "laptop", (None, 10));
    task.work = PooledWork::Start {
        edits: Box::default(),
        launch: Box::new(Launch {
            target: Some("https://forge.example/o/r/issues/7".parse().unwrap()),
            item_labels: Some(vec!["hotfix".into()]),
            ..Launch::default()
        }),
        caller: shoal_protocol::hub::routing::Vouched::User,
        asked_at_once: false,
    };
    task
}

#[tokio::test]
async fn a_pooled_start_takes_the_mode_its_labels_call_for_under_this_machine_s_modes() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let registered = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let task = labelled_start();
    let mode = manager.offered_mode(&task, Some(&registered.id)).await;
    assert_eq!(mode, None);
    configure(
        &manager,
        "[modes.hotfix]\nworktree = true\nlabel = \"hotfix\"\n",
    )
    .await;
    let mode = manager.offered_mode(&task, Some(&registered.id)).await;
    assert_eq!(mode, Some(ModeName::from("hotfix")));
}

/// A space handed over weighs as the mode its agent ran in on the machine
/// it left, so a heavy agent takes a heavy slot where the default mode is
/// light.
#[tokio::test]
async fn a_space_handed_over_takes_the_mode_its_start_names() {
    let (_root, manager) = manager().await;
    let mut task = shoal_protocol::test_support::pooled_task("handed", 4, "laptop", (None, 10));
    task.request.agent = Some(shoal_protocol::placement::snapshot::AgentStart {
        mode: Some("worker".into()),
        ..Default::default()
    });
    task.work = PooledWork::Handover {
        from: "laptop".to_owned().into(),
        rank: shoal_protocol::rank::CarriedRank {
            priority: None,
            tier: shoal_protocol::rank::Tier::Started,
            created_at: shoal_protocol::time::UnixTime::from_seconds(1),
        },
    };
    let mode = manager.offered_mode(&task, None).await;
    assert_eq!(mode, Some(ModeName::from("worker")));
}

#[test]
fn a_claim_holds_room_while_its_bid_or_grant_is_live() {
    let held = [ClaimStep::Bidding, ClaimStep::Claimed, ClaimStep::Recorded];
    assert!(held.into_iter().all(|step| held_step(step).is_some()));
    let free = [ClaimStep::Expired, ClaimStep::Returning, ClaimStep::Queued];
    assert!(free.into_iter().all(|step| held_step(step).is_none()));
}
