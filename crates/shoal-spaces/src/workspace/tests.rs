use shoal_protocol::space_names::SpaceSelector;

use crate::protocol::CreationOptions;
use crate::scope::Caller;
use crate::stand_in::Fixture;

use super::added::AddedWorktree;

#[tokio::test]
async fn every_worktree_lists_a_held_worktree_as_its_holder_acts_in_it() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let space = (manager.create_workspace(&repository.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let added = AddedWorktree {
        repository: None,
        sent_from: None,
        linked_from: None,
        start: crate::protocol::WorktreeStart::Branch {
            branch: Some("second".into()),
            base: None,
        },
        path: None,
        git_profile: None,
        issue: None,
        options: CreationOptions::default(),
    };
    let held = (manager.spaces)
        .add_worktree_for(
            &manager.daemon(),
            Some(&SpaceSelector::id(&space.id)),
            added,
            None,
            Caller::root(),
        )
        .await
        .unwrap()
        .workspace;

    let records = manager.spaces.records.clone();
    let listed = (manager.store)
        .read(move |db| super::every_worktree(db, &*records))
        .await
        .unwrap();

    let listed: Vec<_> = (listed.iter())
        .map(|worktree| (&worktree.id, &worktree.repository.worktree.id))
        .collect();
    let (own, held) = (&space.repository.worktree.id, &held.repository.worktree.id);
    assert_eq!(listed.len(), 2, "{listed:?}");
    assert!(listed.contains(&(&space.id, own)), "{listed:?}");
    assert!(listed.contains(&(&space.id, held)), "{listed:?}");
}
