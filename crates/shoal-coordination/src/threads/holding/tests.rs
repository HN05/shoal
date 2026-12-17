use shoal_protocol::threads::{Thread, ThreadKeeper, ThreadNumber};

use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::threads::tests::{caller, full, kept, open, tree};

async fn hold(fixture: &Fixture, caller: &Caller, thread: &Thread, reason: &str) -> Thread {
    (fixture.coordination)
        .hold_thread(&**fixture, caller, full(thread), Some(reason.to_owned()))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_thread_shows_its_holds_and_each_party_releases_only_its_own() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let held = hold(fixture, Caller::root(), &thread, "Design note").await;
    let holds: Vec<(&ThreadKeeper, Option<&str>)> = (held.holds.iter())
        .map(|hold| (&hold.keeper, hold.reason.as_deref()))
        .collect();
    assert_eq!(holds, [(&ThreadKeeper::User, Some("Design note"))]);
    let refused = (fixture.coordination)
        .release_thread(&**fixture, &caller(&tree.child), full(&thread))
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("no hold of yours"), "{refused}");
}

#[tokio::test]
async fn a_released_thread_stays_until_a_removal_ends_it() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    hold(fixture, Caller::root(), &thread, "Design note").await;
    fixture.forget(&tree.parent.id).await;
    let child_s = ThreadNumber::Full(thread.number_of(&tree.child.id).unwrap());
    let released = (fixture.coordination)
        .release_thread(&**fixture, Caller::root(), child_s)
        .await
        .unwrap();
    assert!(released.holds.is_empty(), "{released:?}");
    assert!(kept(fixture, &thread).await);
    fixture.forget(&tree.child.id).await;
    assert!(!kept(fixture, &thread).await);
}

#[tokio::test]
async fn a_space_that_holds_a_thread_numbers_it_once_the_others_are_gone() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let held = hold(fixture, &caller(&tree.sibling), &thread, "Design note").await;
    let number = (held.number_of(&tree.sibling.id)).unwrap_or_else(|| panic!("{held:?}"));
    fixture.forget(&tree.parent.id).await;
    fixture.forget(&tree.child.id).await;
    let released = (fixture.coordination)
        .release_thread(
            &**fixture,
            &caller(&tree.sibling),
            ThreadNumber::Full(number),
        )
        .await
        .unwrap();
    assert_eq!(released.number_of(&tree.sibling.id), Some(number));
}
