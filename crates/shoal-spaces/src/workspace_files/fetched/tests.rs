use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_protocol::{
    hub::{
        Member,
        directory::{Listed, RepositoryOrigin},
    },
    model::Located,
    repository::OriginKey,
    space_names::SpaceSelector,
};

#[tokio::test]
async fn fetched_copies_go_beside_the_workspaces_of_their_repository() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "charts".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let directory = manager
        .spaces
        .fetched_directory(&*manager, Caller::root(), &selector)
        .await
        .unwrap();
    let home = crate::shoal_dirs::ShoalDir::of(&repo, crate::shoal_dirs::Contents::Fetched);
    assert_eq!(directory.path, home.root().join(workspace.id.as_str()));
    assert!(home.is_own() && directory.path.is_dir());
}

#[tokio::test]
async fn another_machine_s_space_fetches_into_the_registration_whose_record_holds_its_origin() {
    const RECORDED: &str = "https://forge.example/team/repo.git";
    let fixture = Fixture::new().await;
    let repository = fixture.repository("repo").await;
    let git = |args: &[&str]| shoal_core::test_support::git(&repository.path, args);
    git(&["remote", "add", "origin", RECORDED]);
    fixture.read_origins().await.unwrap();
    let renamed = "https://forge.example/team/renamed.git";
    git(&["remote", "set-url", "origin", renamed]);
    let listed: Listed = serde_json::from_value(serde_json::json!({
        "machine": "desk",
        "parent": shoal_ids::space_ids::SpaceId::ROOT, "reported_at": 0,
        "id": "s9",
        "number": 9,
        "name": "work",
        "repository": RepositoryOrigin {
            origin: Some(OriginKey::of(RECORDED)),
            url: None,
            name: "repo".to_owned(),
        },
        "status": "inactive",
    }))
    .unwrap();
    let located = Located::Elsewhere {
        space: Box::new(listed),
        machine: Box::new(Member::unlisted("desk".into())),
    };
    let found = super::registered_for(&*fixture.daemon, &located)
        .await
        .unwrap();
    assert_eq!(found.map(|found| found.id), Some(repository.id));
}
