use shoal_protocol::references::WrittenIn;
use shoal_protocol::{space_names::SpaceSelector, threads::Thread};

use crate::alerts::AlertKind;
use crate::model::Workspace;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::threads::tests::{alerts, caller, full, open, send, tree, users};

/// `caller` invites `spaces` into `thread` with `note`.
async fn invite(
    fixture: &Fixture,
    caller: &Caller,
    thread: &Thread,
    spaces: &[SpaceSelector],
    note: Option<&str>,
) -> anyhow::Result<Thread> {
    (fixture.coordination)
        .invite_to_thread(
            &**fixture,
            caller,
            full(thread),
            spaces,
            note.map(String::from),
            &WrittenIn::HERE,
        )
        .await
}

fn space(workspace: &Workspace) -> SpaceSelector {
    SpaceSelector::id(&workspace.id)
}

#[tokio::test]
async fn an_invited_space_numbers_the_thread_reads_the_note_and_hears_later_posts() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let invited = invite(
        fixture,
        &caller(&tree.parent),
        &thread,
        &[space(&tree.sibling)],
        Some("Check the plan with us"),
    )
    .await
    .unwrap();
    assert!(invited.number_of(&tree.sibling.id).is_some());
    let told = alerts(fixture, &tree.sibling).await.join("\n");
    assert!(told.contains("Check the plan with us"), "{told}");
    send(fixture, &caller(&tree.child), &thread, "Postgres it is").await;
    let told = alerts(fixture, &tree.sibling).await.join("\n");
    assert!(told.contains("Postgres it is"), "{told}");
}

#[tokio::test]
async fn an_invite_of_the_user_alerts_the_user_with_the_note() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let user = SpaceSelector::Number(Default::default());
    invite(
        fixture,
        &caller(&tree.child),
        &thread,
        &[user],
        Some("Plan: one table"),
    )
    .await
    .unwrap();
    let told = users(fixture, AlertKind::ThreadInvited).await.join("\n");
    assert!(told.contains("Plan: one table"), "{told}");
}

#[tokio::test]
async fn the_user_an_invite_linked_unlinks_and_hears_no_later_posts() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let user = SpaceSelector::Number(Default::default());
    invite(
        fixture,
        &caller(&tree.child),
        &thread,
        std::slice::from_ref(&user),
        None,
    )
    .await
    .unwrap();
    send(
        fixture,
        &caller(&tree.child),
        &thread,
        "Postgres or SQLite?",
    )
    .await;
    (fixture.coordination)
        .link_thread(&**fixture, Caller::root(), &user, thread.number, false)
        .await
        .unwrap();
    send(fixture, &caller(&tree.child), &thread, "Postgres it is").await;
    let told = users(fixture, AlertKind::ThreadPosted).await.join("\n");
    assert!(told.contains("Postgres or SQLite?"), "{told}");
    assert!(!told.contains("Postgres it is"), "{told}");
}

#[tokio::test]
async fn an_invite_of_a_party_that_takes_part_already_is_refused() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let refused = invite(
        fixture,
        &caller(&tree.parent),
        &thread,
        &[space(&tree.child)],
        None,
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(refused.contains("already"), "{refused}");
}
