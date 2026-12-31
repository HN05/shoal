use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::progress::Blocker;
use shoal_protocol::space_names::SpaceSelector;

use crate::stand_in;

#[tokio::test]
async fn a_pooled_start_names_the_spaces_it_copies_and_waits_for_by_id() {
    let manager = stand_in::Fixture::new().await;
    let repo = manager.repository("repo").await;
    let api = (manager.create_workspace(&repo.id, "api".into(), None, None, None))
        .await
        .unwrap();
    let (by_number, by_id) = (
        SpaceSelector::Number(api.number),
        SpaceSelector::id(&api.id),
    );
    let mut launch = Launch {
        copy: Some(SpaceChoice::Space(by_number.clone())),
        ..Launch::default()
    };
    (manager.spaces.copy_by_id(&*manager, &mut launch))
        .await
        .unwrap();
    assert_eq!(launch.copy, Some(SpaceChoice::Space(by_id.clone())));
    let entry = "00000000-0000-4000-8000-000000000001";
    let blockers = vec![
        Blocker::Space(by_number.to_string()),
        Blocker::Space(entry.into()),
    ];
    let kept = manager.spaces.blockers_by_id(&*manager, blockers).await;
    assert_eq!(kept.unwrap(), [by_id.to_string(), entry.to_owned()]);
    let gone = vec![Blocker::Space("s999".into())];
    let refused = manager.spaces.blockers_by_id(&*manager, gone).await;
    assert!(refused.is_err(), "{refused:?}");
    manager.store.shutdown().await;
}

#[tokio::test]
async fn a_pooled_start_names_the_spaces_and_worktrees_it_reads_by_id() {
    let manager = stand_in::Fixture::new().await;
    let repo = manager.repository("repo").await;
    let api = (manager.create_workspace(&repo.id, "api".into(), None, None, None))
        .await
        .unwrap();
    let worktree = &api.repository.worktree;
    let mut launch = Launch {
        reads: vec![SpaceSelector::Number(api.number)],
        read_worktrees: vec![WorktreeSelector::Number(worktree.number)],
        ..Launch::default()
    };

    (manager.spaces.reads_by_id(&*manager, &mut launch))
        .await
        .unwrap();

    assert_eq!(launch.reads, [SpaceSelector::id(&api.id)]);
    let by_id = WorktreeSelector::Id(worktree.id.clone());
    assert_eq!(launch.read_worktrees, [by_id]);
    let mut gone = Launch {
        reads: vec![SpaceSelector::parse("s999").unwrap()],
        ..Launch::default()
    };
    let refused = manager.spaces.reads_by_id(&*manager, &mut gone).await;
    assert!(refused.is_err(), "{refused:?}");
    manager.store.shutdown().await;
}
