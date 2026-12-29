use super::*;
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_store::test_support::seeds;
use std::cell::RefCell;

/// The state once the workspaces `ids` have recorded `/work/<id>`.
fn recorded(ids: &[&str]) -> Arc<State> {
    let schemas = crate::migrations::TESTED;
    let mut db = shoal_store::test_support::migrated_with(schemas).unwrap();
    shoal_store::test_support::seeded(&mut db, |tx| {
        for id in ids {
            seeds::ready_workspace(tx, "repo", id, id)?;
        }
        Ok(())
    })
    .unwrap();
    let read = shoal_store::test_support::read_with(&db, schemas).unwrap();
    Arc::new(read.state().clone())
}

/// Checks `shared/topic` in `directory` as the store moves through `states`.
fn check_through(directory: &Path, states: Vec<Arc<State>>) -> Result<()> {
    let states = RefCell::new(states.into_iter());
    let latest = || states.borrow_mut().next().expect("another state");
    check_free_directory(latest, directory, "shared/topic")
}

#[test]
fn a_chosen_directory_is_checked_against_the_state_it_was_chosen_from() {
    let root = tempfile::tempdir().unwrap();
    check_through(root.path(), vec![recorded(&[])]).unwrap();
    check_through(root.path(), vec![recorded(&["shared-topic"])]).unwrap();
}

#[test]
fn a_chosen_directory_another_start_took_meanwhile_gives_way_to_the_next() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("shared-topic")).unwrap();
    let states = vec![recorded(&[]), recorded(&["shared-topic"])];
    check_through(root.path(), states).unwrap();
}

#[test]
fn a_chosen_directory_no_workspace_records_is_refused_while_it_exists() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("shared-topic")).unwrap();
    let error = check_through(root.path(), vec![recorded(&[]), recorded(&[])]).unwrap_err();
    assert!(error.to_string().contains("already exists"), "{error:#}");
}

#[tokio::test]
async fn workspaces_stay_out_of_the_directories_shoal_keeps() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let directory = repo.workspaces_dir.clone();
    for reserved in [
        ".seed/inside",
        ".caches",
        ".tmp/id",
        ".attachments/id",
        ".sessions/feature",
    ] {
        let location = manager
            .spaces
            .workspace_location(&*manager, &repo, &directory.join(reserved))
            .await;
        assert!(
            location.is_err(),
            "{reserved} of {}: {location:?}",
            directory.display()
        );
    }
    manager
        .spaces
        .workspace_location(&*manager, &repo, &directory.join("feature"))
        .await
        .unwrap();
}
