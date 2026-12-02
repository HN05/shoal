use shoal_core::test_support::{git, repository};
use shoal_protocol::model::Repository;

use crate::stand_in::{StandIn, service};

/// A registered repository `name` under `root` whose origin is `origin`.
fn registered(root: &std::path::Path, name: &str, origin: &str) -> Repository {
    let path = repository(root, name);
    git(&path, &["remote", "add", "origin", origin]);
    shoal_protocol::test_support::repository(name, &path)
}

#[tokio::test]
async fn a_name_or_url_finds_the_registered_repository_it_names() {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let links = service(root.path(), store, "");
    let mut daemon = StandIn {
        repositories: vec![
            registered(root.path(), "repo", "https://github.com/team/repo"),
            registered(root.path(), "other", "https://github.com/team/other"),
        ],
        ..StandIn::default()
    };
    let ids: Vec<_> = (daemon.repositories.iter())
        .map(|repo| repo.id.clone())
        .collect();
    for (named, found) in [
        ("team/other", Some(&ids[1])),
        ("https://github.com/team/repo", Some(&ids[0])),
        ("team/unregistered", None),
    ] {
        let registered = links.registered_named(&daemon, Some(named)).await.unwrap();
        assert_eq!(registered.as_ref().map(|repo| &repo.id), found, "{named}");
    }
    // A name two registrations answer to names neither.
    let copy = registered(root.path(), "copy", "https://github.com/team/repo");
    daemon.repositories.push(copy);
    let twice = links.registered_named(&daemon, Some("team/repo")).await;
    assert!(twice.is_err(), "{twice:?}");
    // A checkout whose origin names no forge fails the lookup rather than
    // passing for a repository that is not registered.
    daemon.repositories.pop();
    let broken = registered(root.path(), "broken", "not a forge remote");
    daemon.repositories.push(broken);
    let found = links
        .registered_named(&daemon, Some("team/unregistered"))
        .await;
    assert!(found.is_err(), "{found:?}");
}
