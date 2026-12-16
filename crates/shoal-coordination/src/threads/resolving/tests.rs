use shoal_daemon_base::signals::Wake;
use shoal_protocol::threads::{
    Outcome, OutcomeKind, Resolution, Resolving, Sender, Side, Thread, ThreadNumber,
};

use crate::follow_ups::FollowUps;
use crate::item_numbers::ItemNumber;
use crate::refusal::{Reason, Refusal};
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::threads::tests::{caller, finding, full, open, send, tree};

#[tokio::test]
async fn a_resolution_tells_the_other_side_and_reopening_an_open_thread_changes_nothing() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    let thread = send(fixture, &child, &thread, "Which port?").await;
    let coordination = &fixture.coordination;
    let reopened = coordination.record_resolution(&thread, Side::Opener, None, "child".into());
    assert_eq!(reopened.await.unwrap().1, FollowUps::default());
    let answered = Resolution {
        outcome: Outcome::Answered,
        by: Sender::Space,
        by_space: Some(tree.child.id.clone()),
        resolved_at: crate::time::UnixTime::now(),
    };
    let resolved =
        coordination.record_resolution(&thread, Side::Opener, Some(answered), "child".into());
    let told = FollowUps::wake(Wake::Threads).and(FollowUps::wake(Wake::Messages));
    assert_eq!(resolved.await.unwrap().1, told);
}

/// Resolving `thread` of `from` as a duplicate of `of`.
async fn resolve_duplicate(
    fixture: &Fixture,
    from: &Caller,
    thread: &Thread,
    of: ItemNumber,
) -> anyhow::Result<Thread> {
    let resolving = Resolving {
        outcome: Some(OutcomeKind::Duplicate),
        of: Some(ThreadNumber::Full(of)),
        ..Resolving::default()
    };
    (fixture.coordination)
        .resolve_thread(&**fixture, from, full(thread), resolving)
        .await
}

#[tokio::test]
async fn a_thread_resolves_as_a_duplicate_of_another_it_reads() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let first = open(fixture, &child, None).await;
    let second = open(fixture, &child, None).await;
    let resolved = resolve_duplicate(fixture, &child, &second, first.number).await;
    assert_eq!(
        resolved
            .unwrap()
            .resolution
            .map(|resolution| resolution.outcome),
        Some(Outcome::Duplicate { of: first.number })
    );
}

#[tokio::test]
async fn a_duplicate_of_a_thread_no_machine_has_is_refused_by_that_thread() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    let missing = ItemNumber {
        space: 99.into(),
        item: 1,
    };
    let error = resolve_duplicate(fixture, &child, &thread, missing)
        .await
        .unwrap_err();
    let message = format!("{error:#}");
    let names = format!("--of names thread {}", missing.thread());
    assert!(message.contains(&names), "{message}");
    assert_eq!(Reason::of(&error), Some(Reason::NotFound), "{message}");
    // A refusal naming an absent space would send the request to the
    // machine of space 99, which has no thread of the child's.
    assert!(Refusal::absent_space(&error).is_none(), "{message}");
}

#[tokio::test]
async fn a_thread_is_no_duplicate_of_itself_by_another_party_s_number() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    let theirs = thread.number_of(&tree.parent.id).unwrap();
    assert_ne!(theirs, thread.number);
    let error = resolve_duplicate(fixture, &child, &thread, theirs)
        .await
        .unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("no duplicate of itself"), "{message}");
}

#[tokio::test]
async fn a_finding_dismissed_on_the_forge_is_settled_for_the_user_naming_who() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = finding(fixture, &tree.child, &tree.sibling).await;
    let dismissed = fixture
        .coordination
        .dismiss_finding(&**fixture, &thread, "ann".into())
        .await
        .unwrap();
    let resolution = dismissed.resolution.expect("the finding is settled");
    let login = "ann".to_owned();
    assert_eq!(resolution.outcome, Outcome::Dismissed { login });
    assert_eq!(resolution.by, Sender::User);
}
