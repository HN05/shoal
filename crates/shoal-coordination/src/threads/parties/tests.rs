use shoal_daemon_base::callers::reach::Question;
use shoal_protocol::approvals::{Asking, OutsideReach};
use shoal_protocol::references::WrittenIn;
use shoal_protocol::threads::{OutcomeKind, Resolving, Thread};

use crate::{
    scope::Caller,
    stand_in::Fixture,
    threads::tests::{Tree, caller, finding, full, open, post, reading, send, tree},
};

/// The tree with a thread its child opened with its parent, which holds
/// it, and a post in it.
async fn child_thread() -> (Tree, Thread) {
    let tree = tree().await;
    let child = caller(&tree.child);
    let thread = open(&tree.fixture, &child, None).await;
    let thread = send(&tree.fixture, &child, &thread, "Postgres or SQLite?").await;
    (tree, thread)
}

async fn read(fixture: &Fixture, reader: &Caller, thread: &Thread) -> anyhow::Result<Thread> {
    (fixture.coordination)
        .thread(&**fixture, reader, full(thread))
        .await
}

#[tokio::test]
async fn a_space_reads_the_threads_of_a_space_outside_its_subtree() {
    let (tree, thread) = child_thread().await;
    let read = read(&tree.fixture, &caller(&tree.beside), &thread).await;
    assert_eq!(read.unwrap().posts.len(), thread.posts.len());
}

#[tokio::test]
async fn a_space_that_reads_only_its_subtree_reads_no_thread_outside_it() {
    let (tree, thread) = child_thread().await;
    let fixture = &tree.fixture;
    let narrow = reading(fixture, "deny").await;
    let refused = read(fixture, &narrow, &thread).await;
    let refused = format!("{:#}", refused.unwrap_err());
    assert!(refused.contains("not yours to read"), "{refused}");
}

#[tokio::test]
async fn a_space_that_proposes_reads_asks_to_read_the_threads_space() {
    let (tree, thread) = child_thread().await;
    let fixture = &tree.fixture;
    let proposing = reading(fixture, "propose").await;
    let refused = read(fixture, &proposing, &thread).await;
    let refused = refused.unwrap_err();
    let outside = refused.downcast_ref::<OutsideReach>();
    let asking = outside.map(|outside| outside.asking.as_slice());
    let expected = Asking {
        question: Question::Read,
        reached: thread.space_id.clone().into(),
    };
    assert_eq!(asking, Some([expected].as_slice()), "{refused:#}");
}

#[tokio::test]
async fn a_space_that_only_reads_a_thread_posts_nothing_in_it() {
    let (tree, thread) = child_thread().await;
    let fixture = &tree.fixture;
    let beside = caller(&tree.beside);
    let posted = fixture.coordination.post_to_thread(
        &**fixture,
        &beside,
        full(&thread),
        post("SQLite"),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    );
    let refused = format!("{:#}", posted.await.unwrap_err());
    assert!(refused.contains("take no part"), "{refused}");
}

#[tokio::test]
async fn a_space_reads_another_space_s_finding_but_resolving_it_names_its_coordinator() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    let thread = finding(fixture, &tree.child, &tree.sibling).await;
    let beside = caller(&tree.beside);
    read(fixture, &beside, &thread).await.unwrap();
    let fixed = Resolving {
        outcome: Some(OutcomeKind::Fixed),
        ..Resolving::default()
    };
    let resolved = (fixture.coordination).resolve_thread(&**fixture, &beside, full(&thread), fixed);
    let refused = format!("{:#}", resolved.await.unwrap_err());
    let coordinator = format!(" {} coordinates it", tree.parent.name);
    assert!(refused.ends_with(&coordinator), "{refused}");
}
