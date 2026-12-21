use shoal_core::test_support::{commit, git};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;
use shoal_refs::CommitId;

use crate::model::Access;
use crate::stand_in::Fixture;

fn head(path: &std::path::Path) -> CommitId {
    CommitId::from(git(path, &["rev-parse", "HEAD"]).trim())
}

#[tokio::test]
async fn a_reviewer_reads_its_worktree_with_a_hold_and_still_moves_to_a_new_head() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let reviewed = head(&repository.path);
    let name = SpaceName::derive("Review", "review");

    let reviewer = (manager.spaces)
        .create_reviewer_workspace(&*manager, &repository.id, SpaceId::root(), &reviewed, name)
        .await
        .unwrap();

    let worktree = &reviewer.repository.worktree.id;
    let accesses = crate::accesses::records::accessors(&manager.store.state(), worktree);
    assert!(
        matches!(accesses.as_slice(),
            [access] if access.space == reviewer.id && access.hold && access.access == Access::Read),
        "{accesses:?}"
    );
    std::fs::write(repository.path.join("later"), "later\n").unwrap();
    commit(&repository.path, "later");
    let later = head(&repository.path);
    (manager.spaces)
        .move_reviewer_workspace(&*manager, &reviewer.id, &later)
        .await
        .unwrap();
    assert_eq!(head(&reviewer.path), later);
}
