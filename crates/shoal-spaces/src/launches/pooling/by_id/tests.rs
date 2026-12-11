use shoal_protocol::launches::{Launch, SpaceChoice};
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
    let blockers = vec![
        Blocker::Space(by_number.to_string()),
        Blocker::Space("s999".into()),
    ];
    let kept = manager.spaces.blockers_by_id(&*manager, blockers).await;
    assert_eq!(kept, [by_id.to_string(), "s999".to_owned()]);
    manager.store.shutdown().await;
}
