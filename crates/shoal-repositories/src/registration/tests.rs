use shoal_core::test_support::{git, repository};
use shoal_protocol::validate::MAX_NAME_LEN;

use crate::{
    root::tests::excluded_root, root::tests::nothing, spotlight::Layout, stand_in::Fixture,
};

#[tokio::test]
async fn a_contribution_clones_a_url_and_keeps_an_existing_registration() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let path = repository(fixture.root.path(), "repo");
    let source = path.to_str().unwrap().to_owned();
    let contributed = repositories.register_contribution(source.clone(), None);
    assert!(contributed.await.is_err());
    let registered = repositories
        .register(source.as_str().into(), None, None)
        .await
        .unwrap();
    let again = repositories.register_contribution(source, None);
    let (again, _hold) = again.await.unwrap();
    assert_eq!(again.id, registered.id);
    assert!(!again.contribution);
}

#[tokio::test]
async fn registration_keeps_a_checkout_in_a_root_spotlight_indexes() {
    let (_temp, parent, mut root) = excluded_root();
    root.layout = Layout::AsFound;
    let project = root.path.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let checkout = repository(&project, "checkout");
    let (path, directory) = super::local_checkout_location(
        checkout.to_str().unwrap(),
        &root,
        &parent.join("state"),
        "checkout",
        &nothing(),
    )
    .await
    .unwrap();
    assert_eq!(path, checkout);
    assert_eq!(directory, project);
}

#[tokio::test]
async fn no_clone_lands_where_its_own_local_config_belongs() {
    let fixture = Fixture::new().await;
    let root = fixture.root_dir();
    let cloned = fixture
        .repositories
        .register(
            "https://example.test/team/project.git".into(),
            Some("project".into()),
            Some(root.join("project").join(".shoal")),
        )
        .await;
    assert!(cloned.is_err());
    assert!(!root.join("project").exists());
}

#[tokio::test]
async fn a_name_inferred_with_a_selectors_shape_takes_a_suffix() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let path = repository(fixture.root.path(), "r12");
    let source = path.to_str().unwrap();

    let registered = repositories.register(source.into(), None, None).await;

    assert_eq!(registered.unwrap().display_name(), "r12-1");
    let elsewhere = fixture.root.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let other = repository(&elsewhere, "r12");
    let second = repositories.register(other.to_str().unwrap().into(), None, None);
    assert_eq!(second.await.unwrap().display_name(), "r12-2");
}

#[tokio::test]
async fn a_suffixed_inferred_name_is_shortened_to_fit() {
    let fixture = Fixture::new().await;
    let long = format!("{}7", "r".repeat(MAX_NAME_LEN - 1));
    let path = repository(fixture.root.path(), &long);

    let registered = (fixture.repositories).register(path.to_str().unwrap().into(), None, None);

    let expected = format!("{}-1", &long[..MAX_NAME_LEN - 2]);
    assert_eq!(registered.await.unwrap().display_name(), expected);
}

#[tokio::test]
async fn naming_refuses_a_selectors_shape() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let path = repository(fixture.root.path(), "repo");
    let source = path.to_str().unwrap();

    let refused = repositories.register(source.into(), Some("r12".into()), None);

    assert!(refused.await.is_err());
    let registered = repositories.register(source.into(), None, None).await;
    let renamed = repositories.rename(registered.unwrap().id, "pr4".into());
    assert!(renamed.await.is_err());
}

#[tokio::test]
async fn registering_a_repository_by_its_number_renames_it() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let path = repository(fixture.root.path(), "app");
    let registered = repositories.register(path.to_str().unwrap().into(), None, None);
    let registered = registered.await.unwrap();

    let renamed = repositories.register("1".into(), Some("web".into()), None);

    let renamed = renamed.await.unwrap();
    assert_eq!(renamed.id, registered.id);
    assert_eq!(renamed.display_name(), "web");
}

#[tokio::test]
async fn registering_a_number_no_repository_holds_is_refused() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let path = repository(fixture.root.path(), "12");
    let registered = repositories.register(path.to_str().unwrap().into(), None, None);
    let registered = registered.await.unwrap();

    let refused = repositories.register("12".into(), Some("web".into()), None);

    let error = refused.await.unwrap_err();
    assert!(
        shoal_core::repository::NotRegistered::refused(&error),
        "{error:#}"
    );
    let kept = repositories.list();
    assert_eq!(kept[0].display_name(), registered.display_name());
}

#[tokio::test]
async fn each_registration_takes_the_smallest_number_free() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let mut numbers = Vec::new();
    for name in ["web", "app"] {
        let path = repository(fixture.root.path(), name);
        let registered = repositories.register(path.to_str().unwrap().into(), None, None);
        numbers.push(registered.await.unwrap().number);
    }
    assert_eq!(numbers, [1, 2]);
}

#[tokio::test]
async fn adding_a_clone_s_new_remote_url_selects_that_clone() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let path = repository(fixture.root.path(), "repo");
    let bare = fixture.root.path().join("origin.git");
    let (path, bare) = (path.to_str().unwrap(), bare.to_str().unwrap());
    git(fixture.root.path(), &["clone", "-q", "--bare", path, bare]);
    let url = format!("file://{bare}");
    let cloned = repositories.register(url.as_str().into(), None, None);
    let cloned = cloned.await.unwrap();
    let renamed = "https://forge.test/team/renamed.git";
    git(&cloned.path, &["remote", "set-url", "origin", renamed]);
    repositories.record_origin(&cloned.id).await;

    let added = repositories
        .register(renamed.into(), None, None)
        .await
        .unwrap();
    assert_eq!(added.id, cloned.id);
    assert_eq!(repositories.list().len(), 1);
}
