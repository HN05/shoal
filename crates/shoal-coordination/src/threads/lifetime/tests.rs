use shoal_protocol::threads::Thread;

use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::threads::holds::{self, Keeper};
use crate::threads::stored;
use crate::threads::tests::{caller, open, send, tree};

/// Whether this machine still keeps the thread `thread`.
async fn kept(fixture: &Fixture, thread: &Thread) -> bool {
    let id = thread.id;
    (fixture.store())
        .read(move |db| Ok(stored::get(db.state(), id).is_some()))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_thread_goes_once_a_removal_leaves_it_one_holder() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    fixture.forget(&tree.parent.id).await;
    assert!(!kept(fixture, &thread).await);
}

#[tokio::test]
async fn the_user_taking_part_is_a_holder() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    send(fixture, Caller::root(), &thread, "Keep me posted").await;
    fixture.forget(&tree.parent.id).await;
    assert!(kept(fixture, &thread).await);
}

#[tokio::test]
async fn a_thread_waits_for_a_space_a_restore_may_bring_back() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let child = tree.child.id.clone();
    (fixture.store())
        .write(move |tx| {
            shoal_store::test_support::seeds::removal_record(tx, &child, None);
            Ok(())
        })
        .await
        .unwrap();
    fixture.forget(&tree.parent.id).await;
    assert!(kept(fixture, &thread).await);
}

/// Place the user's hold on `thread`.
async fn hold(fixture: &Fixture, thread: &Thread) {
    let id = thread.id;
    (fixture.store())
        .write(move |tx| {
            holds::place(tx, id, Keeper::User, None);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_hold_keeps_a_thread_of_one_holder() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    hold(fixture, &thread).await;
    fixture.forget(&tree.parent.id).await;
    assert!(kept(fixture, &thread).await);
}

#[tokio::test]
async fn a_held_thread_goes_once_no_space_numbers_it() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    hold(fixture, &thread).await;
    fixture.forget(&tree.parent.id).await;
    fixture.forget(&tree.child.id).await;
    assert!(!kept(fixture, &thread).await);
}
