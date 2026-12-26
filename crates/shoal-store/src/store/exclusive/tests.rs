use super::Exclusive;
use crate::store::Store;
use crate::store::tests::append_event;

#[tokio::test]
async fn a_database_opens_again_only_once_its_store_shut_down() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.db");
    std::fs::create_dir(root.path().join("nested")).unwrap();
    let respelled = root.path().join("nested/../state.db");
    let store = Store::open(path.clone(), &[]).await.unwrap();

    for spelling in [&path, &respelled] {
        let refused = Store::open(spelling.clone(), &[]).await.err().unwrap();
        assert!(
            format!("{refused:#}").contains("another store"),
            "{refused:#}"
        );
    }
    let last = (store.write(|tx| append_event(tx, "kept")).await).unwrap();
    store.shutdown().await;

    let reopened = Store::open(respelled, &[]).await.unwrap();
    assert_eq!(*reopened.watch_log().borrow(), last);
}

#[tokio::test]
async fn stores_of_different_databases_open_side_by_side() {
    let root = tempfile::tempdir().unwrap();
    let first = Store::open(root.path().join("first.db"), &[]).await;
    let second = Store::open(root.path().join("second.db"), &[]).await;
    assert!(first.is_ok() && second.is_ok());
}

#[test]
fn a_database_is_free_while_a_forked_child_still_holds_a_copy_of_the_lock_file() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.db");
    let exclusive = Exclusive::take(&path).unwrap();
    // A fork copies the descriptor as this does.
    let _copy = exclusive.lock.try_clone().unwrap();

    drop(exclusive);

    assert!(Exclusive::take(&path).is_ok());
}
