use shoal_protocol::test_support;

use super::*;

fn recorded(id: &str, origin: Option<&str>) -> Repository {
    let mut repository = test_support::repository(id, format!("/checkouts/{id}").as_ref());
    repository.origin = origin.map(str::to_owned);
    repository
}

const APP: &str = "https://forge.example/team/app.git";

#[test]
fn a_failed_read_never_clears_a_recorded_origin() {
    let repository = recorded("app", Some(APP));
    assert_eq!(changed_origins([(&repository, Read::Failed)]), []);
}

#[test]
fn a_read_that_finds_no_origin_clears_it() {
    let repository = recorded("app", Some(APP));
    let changed = changed_origins([(&repository, Read::Found(None))]);
    assert_eq!(changed, [(repository.id.clone(), None)]);
}

#[test]
fn only_an_origin_found_changed_is_recorded() {
    let (same, moved) = (recorded("same", Some(APP)), recorded("moved", Some(APP)));
    let elsewhere = "https://forge.example/team/moved.git";
    let changed = changed_origins([
        (&same, Read::Found(Some(APP.into()))),
        (&moved, Read::Found(Some(elsewhere.into()))),
    ]);
    assert_eq!(changed, [(moved.id.clone(), Some(elsewhere.to_owned()))]);
}

#[tokio::test]
async fn a_pass_records_a_checkout_s_origin_and_commits_nothing_while_it_stays() {
    use shoal_core::test_support::{git, repository};

    let fixture = crate::stand_in::Fixture::new().await;
    let repositories = &fixture.repositories;
    let path = repository(fixture.root.path(), "repo");
    let registered = repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    git(&path, &["remote", "add", "origin", APP]);
    repositories
        .record_origins(repositories.list())
        .await
        .unwrap();
    let id = registered.id.clone();
    let listed = repositories.repository(&id).await.unwrap();
    assert_eq!(listed.origin.as_deref(), Some(APP));

    let touched = id.clone();
    (repositories.store)
        .write(move |tx| crate::records::touch(tx, &touched))
        .await
        .unwrap();
    let before = repositories.store.state().sequence();
    repositories
        .record_origins(repositories.list())
        .await
        .unwrap();
    assert_eq!(repositories.store.state().sequence(), before);
    let listed = repositories.repository(&id).await.unwrap();
    assert_eq!(listed.origin.as_deref(), Some(APP));
}

#[tokio::test]
async fn a_checkout_that_is_gone_keeps_its_recorded_origin() {
    use shoal_core::test_support::{git, repository};

    let fixture = crate::stand_in::Fixture::new().await;
    let repositories = &fixture.repositories;
    let path = repository(fixture.root.path(), "repo");
    git(&path, &["remote", "add", "origin", APP]);
    let registered = repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    std::fs::remove_dir_all(&path).unwrap();
    repositories
        .record_origins(repositories.list())
        .await
        .unwrap();
    let listed = repositories.repository(&registered.id).await.unwrap();
    assert_eq!(listed.origin.as_deref(), Some(APP));
}

#[tokio::test]
async fn startup_records_only_the_origins_no_registration_holds() {
    use shoal_core::test_support::{git, repository};

    let fixture = crate::stand_in::Fixture::new().await;
    let repositories = &fixture.repositories;
    let unrecorded = repository(fixture.root.path(), "unrecorded");
    let unrecorded = repositories
        .register(unrecorded.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    git(&unrecorded.path, &["remote", "add", "origin", APP]);
    let recorded = repository(fixture.root.path(), "recorded");
    let tool = "https://forge.example/team/tool.git";
    git(&recorded, &["remote", "add", "origin", tool]);
    let recorded = repositories
        .register(recorded.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let moved = "https://forge.example/team/moved.git";
    git(&recorded.path, &["remote", "set-url", "origin", moved]);

    repositories.record_missing_origins().await;
    let origin_of = async |id| repositories.repository(id).await.unwrap().origin;
    assert_eq!(origin_of(&unrecorded.id).await.as_deref(), Some(APP));
    assert_eq!(origin_of(&recorded.id).await.as_deref(), Some(tool));
}
