use std::path::Path;

use super::*;
use shoal_protocol::test_support::repository;

#[test]
fn only_a_space_without_a_worktree_needs_its_repository_listed() {
    let id = RepositoryId::from("other");
    let own = || Ok(vec![repository("own", Path::new("/repos/own"))]);
    let failed = || Err(anyhow::anyhow!("the daemon is restarting"));

    assert!(listed_repository(&id, true, own()).unwrap().is_none());
    assert!(listed_repository(&id, true, failed()).unwrap().is_none());
    assert!(listed_repository(&id, false, own()).is_err());
    assert!(listed_repository(&id, false, failed()).is_err());

    for in_worktree in [true, false] {
        let listed = Ok(vec![
            repository("own", Path::new("/repos/own")),
            repository("other", Path::new("/repos/other")),
        ]);
        let found = listed_repository(&id, in_worktree, listed).unwrap();
        assert_eq!(found.unwrap().id, id);
    }
}
