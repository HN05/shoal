use shoal_protocol::threads::{Holder, ThreadKind};

use super::*;
use crate::threads::tests::{caller, open, send, tree};
use crate::time::UnixTime;
use shoal_daemon_base::signals::Wake;

/// A thread of `space` held by `holder`, closed for `cause` by `resolver`.
fn closed(space: &str, holder: &str, resolver: &str, cause: CloseCause) -> Thread {
    let space_of = |id: &str| ThreadSpace {
        id: SpaceId::from(id),
        name: None,
        number: None,
    };
    Thread {
        id: 1,
        number: ItemNumber {
            space: 3.into(),
            item: 1,
        },
        space_id: SpaceId::from(space),
        space: space.into(),
        kind: ThreadKind::Question,
        finding: None,
        name: "Which database?".into(),
        opener: Sender::Space,
        opener_space: Some(space_of(space)),
        numbers: Vec::new(),
        holder: Holder::Space(space_of(holder)),
        created_at: UnixTime::from_seconds(1),
        posts: Vec::new(),
        resolution: Some(Resolution {
            outcome: Outcome::Closed { cause },
            by: Sender::Shoal,
            by_space: Some(SpaceId::from(resolver)),
            resolved_at: UnixTime::from_seconds(2),
        }),
        settling: None,
        working: false,
        held: false,
        edits: Vec::new(),
    }
}

#[test]
fn a_thread_reopens_as_the_space_that_closed_it_comes_back() {
    let none = HashSet::new();
    let finished = closed("lead", "worker", "worker", CloseCause::Completion);
    assert!(reopens(
        &finished,
        &"worker".into(),
        CloseCause::Completion,
        &none
    ));
    assert!(!reopens(
        &finished,
        &"worker".into(),
        CloseCause::Removal,
        &none
    ));
    assert!(!reopens(
        &finished,
        &"lead".into(),
        CloseCause::Completion,
        &none
    ));
}

#[test]
fn a_removal_reopens_a_thread_once_every_space_it_involves_is_back() {
    let removed = closed("lead", "worker", "worker", CloseCause::Removal);
    let none = HashSet::new();
    assert!(reopens(
        &removed,
        &"lead".into(),
        CloseCause::Removal,
        &none
    ));
    let worker_gone = HashSet::from([SpaceId::from("worker")]);
    assert!(!reopens(
        &removed,
        &"lead".into(),
        CloseCause::Removal,
        &worker_gone
    ));
}

#[tokio::test]
async fn closing_and_reopening_a_space_s_threads_tell_their_openers() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let child = caller(&tree.child);
    let thread = open(fixture, &child, None).await;
    send(fixture, &child, &thread, "Which port?").await;
    let told = || FollowUps::wake(Wake::Threads).and(FollowUps::wake(Wake::Messages));
    let (parent, records) = (tree.parent.id.clone(), fixture.daemon.clone());
    let (_, closed) = (fixture.store())
        .write(move |tx| close(tx, &*records, &parent, CloseCause::Completion))
        .await
        .unwrap();
    assert_eq!(closed, told());
    let (parent, records) = (tree.parent.id.clone(), fixture.daemon.clone());
    let (_, reopened) = (fixture.store())
        .write(move |tx| reopen(tx, &*records, &parent, CloseCause::Completion))
        .await
        .unwrap();
    assert_eq!(reopened, told());
}
