use shoal_ids::space_ids::SpaceNumber;

use super::{forget_space, number_space};
use crate::stand_in::Fixture;
use crate::threads::tests::{caller, open, tree};

/// The number of the space the thread `id` is numbered in, `Some(None)`
/// while it is unnumbered, or `None` once it is gone.
async fn space_number(fixture: &Fixture, id: i64) -> Option<Option<u32>> {
    let state = fixture.store().state();
    let thread = shoal_store::thread_numbers::get(&state, id)?;
    Some(thread.space_number.map(|space| space.get()))
}

#[tokio::test]
async fn a_space_s_threads_follow_its_number_and_lose_it_with_none() {
    let tree = tree().await;
    let thread = open(&tree.fixture, &caller(&tree.child), None).await;
    for (number, numbered) in [(40, Some(40)), (0, None)] {
        let space = tree.child.id.clone();
        tree.fixture
            .store()
            .write(move |tx| number_space(tx, &space, SpaceNumber::new(number)))
            .await
            .unwrap();
        assert_eq!(space_number(&tree.fixture, thread.id).await, Some(numbered));
    }
}

#[tokio::test]
async fn forgetting_a_space_deletes_the_threads_only_it_numbers() {
    let tree = tree().await;
    // The space beside the tree has no coordinator, so it asks the user,
    // who numbers no thread.
    let forgotten = open(&tree.fixture, &caller(&tree.beside), None).await;
    let kept = open(&tree.fixture, &caller(&tree.sibling), None).await;
    let space = tree.beside.id.clone();
    tree.fixture
        .store()
        .write(move |tx| forget_space(tx, &space))
        .await
        .unwrap();
    assert_eq!(space_number(&tree.fixture, forgotten.id).await, None);
    assert!(space_number(&tree.fixture, kept.id).await.is_some());
}

#[tokio::test]
async fn a_space_that_unlinked_a_thread_it_numbers_still_takes_part() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let root = crate::scope::Caller::root();
    let thread = open(fixture, root, Some(&tree.child)).await;
    let beside = shoal_protocol::space_names::SpaceSelector::id(&tree.beside.id);
    for linked in [true, false] {
        (fixture.coordination)
            .link_thread(&**fixture, root, &beside, thread.number, linked)
            .await
            .unwrap();
    }
    let state = fixture.store().state();
    let stored = super::stored::get(&state, thread.id).unwrap();
    assert!(super::takes_part(&state, stored, &tree.beside.id));
    let parties = super::parties(&state, stored);
    assert!(parties.contains(&tree.beside.id), "{parties:?}");
    let recipients = super::recipients(&state, thread.id);
    assert!(!recipients.contains(&tree.beside.id), "{recipients:?}");
}

#[tokio::test]
async fn a_thread_waits_for_a_restore_of_the_space_it_was_opened_in() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let root = crate::scope::Caller::root();
    let thread = open(fixture, root, Some(&tree.child)).await;
    let beside = shoal_protocol::space_names::SpaceSelector::id(&tree.beside.id);
    (fixture.coordination)
        .link_thread(&**fixture, root, &beside, thread.number, true)
        .await
        .unwrap();
    // The space it was opened in goes with a removal record, which a
    // restore takes back; the last other party goes without one.
    let (child, other) = (tree.child.id.clone(), tree.beside.id.clone());
    (fixture.store())
        .write(move |tx| {
            shoal_store::test_support::seeds::forget_space(tx, &child)?;
            shoal_store::test_support::seeds::removal_record(tx, &child, None);
            shoal_store::test_support::seeds::forget_space(tx, &other)?;
            forget_space(tx, &other)
        })
        .await
        .unwrap();
    assert!(space_number(&tree.fixture, thread.id).await.is_some());
}
