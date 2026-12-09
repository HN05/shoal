use shoal_core::repository::Selector;
use shoal_core::test_support::{git, repository};

use crate::stand_in::Fixture;

#[tokio::test]
async fn a_repository_is_shared_under_its_origin_s_url_and_only_with_one() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let path = repository(fixture.root.path(), "repo");
    let registered = repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    assert!(repositories.share(&registered.id, true).await.is_err());
    let origin = "https://example.test/team/repo.git";
    git(&path, &["remote", "add", "origin", origin]);
    let shared = repositories.share(&registered.id, true).await.unwrap();
    assert_eq!(shared.shared_url.as_deref(), Some(origin));
    let listed = repositories.repository(&registered.id).await.unwrap();
    assert_eq!(listed.shared_url.as_deref(), Some(origin));
    let unshared = repositories.share(&registered.id, false).await.unwrap();
    assert_eq!(unshared.shared_url, None);
}

#[tokio::test]
async fn a_contribution_that_becomes_shared_is_no_longer_removed_on_its_own() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let path = repository(fixture.root.path(), "repo");
    let registered = repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let id = registered.id.clone();
    (repositories.store)
        .write(move |db| {
            let mut repository = crate::records::one(&db.state(), &id)?;
            repository.contribution = true;
            crate::records::write(db, &repository)
        })
        .await
        .unwrap();
    let url = "https://example.test/team/repo.git";
    let shared = (repositories.share_as(&registered.id, Some(url.into())))
        .await
        .unwrap();
    assert!(!shared.contribution);
}

#[tokio::test]
async fn sharing_a_numbered_repository_checks_it_rather_than_a_directory_named_by_the_number() {
    let fixture = Fixture::new().await;
    let unshareable = repository(fixture.root.path(), "1");
    let selector = Selector::Path {
        value: "1".into(),
        path: unshareable,
    };
    fixture
        .repositories
        .ensure_shareable(&selector)
        .await
        .unwrap();
}
