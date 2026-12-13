use std::collections::HashMap;

use shoal_daemon_base::signals::Wake;

use super::move_open;
use crate::follow_ups::FollowUps;
use crate::threads::tests::{caller, forward, open, send, tree};

#[tokio::test]
async fn moving_a_space_s_threads_tells_the_side_that_stays() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    send(fixture, &child, &thread, "Which port?").await;
    let (from, to) = (tree.child.id.clone(), tree.sibling.id.clone());
    let records = fixture.daemon.clone();
    let (moved, follow_ups) = (fixture.store())
        .write(move |tx| move_open(tx, &*records, &from, &to, &HashMap::new()))
        .await
        .unwrap();
    assert_eq!(moved.len(), 1);
    let told = FollowUps::wake(Wake::Threads).and(FollowUps::wake(Wake::Messages));
    assert_eq!(follow_ups, told);
}

#[tokio::test]
async fn moving_a_space_gives_its_forwarded_opener_role_to_the_absorber() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    send(fixture, &caller(&tree.parent), &thread, "Which port?").await;
    let forwarded = forward(fixture, &caller(&tree.parent), &thread, Some(&tree.sibling))
        .await
        .unwrap();
    assert!(forwarded.opened_by(&tree.sibling.id));
    let (from, to) = (tree.sibling.id.clone(), tree.beside.id.clone());
    let records = fixture.daemon.clone();
    let (moved, _) = (fixture.store())
        .write(move |tx| move_open(tx, &*records, &from, &to, &HashMap::new()))
        .await
        .unwrap();
    assert_eq!(moved.len(), 1);
    let state = fixture.store().state();
    let stored = crate::threads::stored::get(&state, thread.id).unwrap();
    assert_eq!(stored.opener_id.as_ref(), Some(&tree.beside.id));
    assert_eq!(stored.space_id, thread.space_id);
}

#[tokio::test]
async fn moving_a_space_gives_its_opener_role_back_to_the_space_the_thread_was_opened_in() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    send(fixture, &caller(&tree.parent), &thread, "Which port?").await;
    forward(fixture, &caller(&tree.parent), &thread, Some(&tree.sibling))
        .await
        .unwrap();
    let (from, to) = (tree.sibling.id.clone(), tree.parent.id.clone());
    let records = fixture.daemon.clone();
    let (moved, _) = (fixture.store())
        .write(move |tx| move_open(tx, &*records, &from, &to, &HashMap::new()))
        .await
        .unwrap();
    assert_eq!(moved.len(), 1);
    let state = fixture.store().state();
    let stored = crate::threads::stored::get(&state, thread.id).unwrap();
    assert_eq!(stored.opener_id.as_ref(), Some(&tree.parent.id));
}

#[tokio::test]
async fn moving_a_participant_links_the_absorber_to_its_threads() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let root = crate::scope::Caller::root();
    let thread = open(fixture, root, Some(&tree.child)).await;
    let sibling = shoal_protocol::space_names::SpaceSelector::id(&tree.sibling.id);
    (fixture.coordination)
        .link_thread(&**fixture, root, &sibling, thread.number, true)
        .await
        .unwrap();
    let (from, to) = (tree.sibling.id.clone(), tree.beside.id.clone());
    let records = fixture.daemon.clone();
    let (moved, _) = (fixture.store())
        .write(move |tx| move_open(tx, &*records, &from, &to, &HashMap::new()))
        .await
        .unwrap();
    assert!(moved.is_empty(), "{moved:?}");
    let state = fixture.store().state();
    let linkers = crate::threads::stored::linkers(&state, thread.id);
    assert!(linkers.contains(&tree.beside.id), "{linkers:?}");
    let numbered = crate::threads::party_numbers::of_thread(&state, thread.id);
    assert!(
        numbered.iter().any(|(space, _)| *space == tree.beside.id),
        "{numbered:?}"
    );
}
