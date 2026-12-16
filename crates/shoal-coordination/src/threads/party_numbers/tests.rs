use shoal_ids::space_ids::SpaceId;
use shoal_protocol::threads::{Thread, ThreadNumber};

use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::threads::tests::{caller, forward, open, send, tree};

use super::StoredPartyNumber;

/// The numbers the migration sample's threads take for the spaces that
/// take part in them.
pub(super) fn records() -> Vec<StoredPartyNumber> {
    [
        ("work", 2, 1),
        ("side", 1, 2),
        ("work", 3, 2),
        ("lead", 3, 3),
    ]
    .into_iter()
    .map(|(space, number, thread)| StoredPartyNumber {
        space_id: space.into(),
        number,
        thread_id: thread,
    })
    .collect()
}

/// The item each of `spaces` numbers `thread` with, none for one that
/// numbers it not.
fn items(thread: &Thread, spaces: &[&SpaceId]) -> Vec<Option<u32>> {
    (spaces.iter())
        .map(|space| thread.number_of(space).map(|number| number.item))
        .collect()
}

/// The thread `caller` names by its own number `item`.
async fn own(fixture: &Fixture, caller: &Caller, item: u32) -> Thread {
    (fixture.coordination)
        .thread(&**fixture, caller, ThreadNumber::Own(item))
        .await
        .unwrap()
}

#[tokio::test]
async fn each_party_numbers_a_thread_with_its_own_next_number() {
    let tree = tree().await;
    let (parent, child) = (&tree.parent.id, &tree.child.id);
    let down = open(&tree.fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let up = open(&tree.fixture, &caller(&tree.child), None).await;
    assert_eq!(items(&down, &[parent, child]), [Some(1), Some(1)]);
    // Each space's sequence counts the thread it holds, so the next one
    // takes its second number on both sides.
    assert_eq!(items(&up, &[child, parent]), [Some(2), Some(2)]);
    assert_eq!(up.canonical(), up.number_of(child).unwrap());
}

#[tokio::test]
async fn a_party_names_a_thread_by_its_own_number_and_reads_that_number() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    open(fixture, &caller(&tree.sibling), None).await;
    let thread = open(fixture, &caller(&tree.child), None).await;
    let read = own(fixture, &caller(&tree.parent), 2).await;
    assert_eq!(read.id, thread.id);
    assert_eq!(Some(read.number), thread.number_of(&tree.parent.id));
    assert_ne!(read.number, read.canonical());
}

#[tokio::test]
async fn a_forward_numbers_the_thread_for_its_new_party_and_changes_no_number() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    // The opener passes its role down to another space below it.
    let forwarded = forward(fixture, &caller(&tree.parent), &thread, Some(&tree.sibling))
        .await
        .unwrap();
    let (parent, child, sibling) = (&tree.parent.id, &tree.child.id, &tree.sibling.id);
    assert_eq!(
        items(&forwarded, &[parent, child, sibling]),
        [Some(1), Some(1), Some(1)]
    );
    assert_eq!(forwarded.canonical(), thread.canonical());
}

#[tokio::test]
async fn a_thread_outlives_the_space_it_was_opened_in_while_two_holders_remain() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    send(fixture, Caller::root(), &thread, "Keep me posted").await;
    let numbered = thread.number_of(&tree.child.id).unwrap();
    let parent = tree.parent.id.clone();
    (fixture.store())
        .write(move |tx| crate::threads::forget_space(tx, &parent))
        .await
        .unwrap();
    // The child still names the thread by its number, which its next
    // thread does not take.
    let kept = own(fixture, &caller(&tree.child), numbered.item).await;
    assert_eq!(kept.id, thread.id);
    let next = open(fixture, &caller(&tree.child), None).await;
    assert_ne!(next.number, numbered);
}

#[tokio::test]
async fn a_link_returns_the_thread_with_the_linker_s_new_number() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, Caller::root(), Some(&tree.child)).await;
    let linked = (fixture.coordination.link_thread(
        &**fixture,
        Caller::root(),
        &shoal_protocol::space_names::SpaceSelector::id(&tree.beside.id),
        thread.number,
        true,
    ))
    .await
    .unwrap();
    assert_eq!(thread.number_of(&tree.beside.id), None);
    assert!(linked.number_of(&tree.beside.id).is_some(), "{linked:?}");
}
