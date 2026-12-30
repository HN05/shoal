use shoal_protocol::threads::{Holder, ThreadKind};

use super::*;
use crate::threads::tests::{caller, open, send, tree};
use crate::time::UnixTime;
use shoal_daemon_base::signals::Wake;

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
        holds: Vec::new(),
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

#[test]
fn a_removal_reopens_a_thread_as_whichever_space_it_involves_comes_back_last() {
    let mut removed = closed("lead", "worker", "worker", CloseCause::Removal);
    removed.opener_space = Some(ThreadSpace {
        id: SpaceId::from("asker"),
        name: None,
        number: None,
    });
    let asker_gone = HashSet::from([SpaceId::from("asker")]);
    assert!(!reopens(
        &removed,
        &"worker".into(),
        CloseCause::Removal,
        &asker_gone
    ));
    let worker_gone = HashSet::from([SpaceId::from("worker")]);
    assert!(!reopens(
        &removed,
        &"asker".into(),
        CloseCause::Removal,
        &worker_gone
    ));
    let none = HashSet::new();
    for restored_last in ["asker", "worker", "lead"] {
        assert!(
            reopens(&removed, &restored_last.into(), CloseCause::Removal, &none),
            "{restored_last}"
        );
    }
}

#[test]
fn an_undone_completion_reopens_a_thread_whose_opener_is_removed() {
    let mut finished = closed("lead", "worker", "worker", CloseCause::Completion);
    finished.opener_space = Some(ThreadSpace {
        id: SpaceId::from("asker"),
        name: None,
        number: None,
    });
    let gone = HashSet::from([SpaceId::from("asker"), SpaceId::from("lead")]);
    assert!(reopens(
        &finished,
        &"worker".into(),
        CloseCause::Completion,
        &gone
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

async fn read(tree: &crate::threads::tests::Tree, number: ItemNumber) -> Thread {
    (tree.fixture.store())
        .read(move |read| records::by_number(read, number))
        .await
        .unwrap()
        .unwrap()
}

fn shoal_posts(thread: &Thread) -> Vec<&str> {
    (thread.posts.iter())
        .filter(|post| post.sender == Sender::Shoal)
        .map(|post| post.post.text.as_str())
        .collect()
}

/// Bring the threads of the child that the parent takes part in to `end`.
async fn follow_parent(tree: &crate::threads::tests::Tree, end: Option<CloseCause>) {
    let (child, parent) = (tree.child.id.clone(), tree.parent.id.clone());
    let records = tree.fixture.daemon.clone();
    (tree.fixture.store())
        .write(move |tx| follow_party(tx, &*records, (&child, &parent), end).map(drop))
        .await
        .unwrap();
}

#[tokio::test]
async fn following_a_party_brings_one_space_s_threads_to_its_end_with_one_closing() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let asked = open(fixture, &caller(&tree.child), None).await;
    send(fixture, &caller(&tree.child), &asked, "Which port?").await;
    let own = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    send(fixture, &caller(&tree.parent), &own, "Which branch?").await;

    follow_parent(&tree, Some(CloseCause::Removal)).await;
    let removed = read(&tree, asked.number).await;
    let cause = CloseCause::Removal;
    assert_eq!(
        removed.resolution.as_ref().unwrap().outcome,
        Outcome::Closed { cause }
    );
    assert_eq!(shoal_posts(&removed).len(), 1);
    assert!(read(&tree, own.number).await.is_open());

    follow_parent(&tree, Some(CloseCause::Completion)).await;
    let finished = read(&tree, asked.number).await;
    let cause = CloseCause::Completion;
    assert_eq!(
        finished.resolution.as_ref().unwrap().outcome,
        Outcome::Closed { cause }
    );
    let texts = shoal_posts(&finished);
    assert_eq!(texts.len(), 1);
    assert!(texts[0].ends_with("finished its work, which closed the thread."));

    follow_parent(&tree, None).await;
    let working = read(&tree, asked.number).await;
    assert!(working.is_open());
    assert_eq!(shoal_posts(&working), Vec::<&str>::new());
}

#[tokio::test]
async fn following_a_party_leaves_a_thread_another_space_closed() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let asked = open(fixture, &caller(&tree.child), None).await;
    send(fixture, &caller(&tree.child), &asked, "Which port?").await;
    let (child, records) = (tree.child.id.clone(), fixture.daemon.clone());
    (fixture.store())
        .write(move |tx| close(tx, &*records, &child, CloseCause::Completion).map(drop))
        .await
        .unwrap();

    follow_parent(&tree, Some(CloseCause::Removal)).await;
    let kept = read(&tree, asked.number).await;
    let resolution = kept.resolution.unwrap();
    let cause = CloseCause::Completion;
    assert_eq!(resolution.outcome, Outcome::Closed { cause });
    assert_eq!(resolution.by_space, Some(tree.child.id.clone()));
}
