use std::collections::{BTreeMap, BTreeSet};

use shoal_protocol::threads::Thread;

use super::{Arrived, Repositories, leave, pack, posted_files, unpack};
use crate::item_numbers::ItemNumber;
use crate::threads::tests::{Tree, caller, open, send, tree};
use crate::threads::{post_files, records};

fn arrived(files: &BTreeMap<i64, i64>) -> Arrived<'_> {
    Arrived {
        repositories: Repositories {
            there: None,
            here: None,
        },
        files,
    }
}

async fn read(tree: &Tree, number: ItemNumber) -> Option<Thread> {
    (tree.fixture.store())
        .read(move |read| records::by_number(read, number))
        .await
        .unwrap()
}

fn texts(thread: &Thread) -> Vec<&str> {
    thread
        .posts
        .iter()
        .map(|post| post.post.text.as_str())
        .collect()
}

/// The child asks its parent, which answers, and the parent asks the child.
async fn asked(tree: &Tree) -> (Thread, Thread) {
    let fixture = &tree.fixture;
    let own = open(fixture, &caller(&tree.child), None).await;
    send(fixture, &caller(&tree.child), &own, "Postgres or SQLite?").await;
    let own = send(fixture, &caller(&tree.parent), &own, "SQLite").await;
    let other = open(fixture, &caller(&tree.parent), Some(&tree.child)).await;
    let other = send(fixture, &caller(&tree.parent), &other, "Which port?").await;
    (own, other)
}

#[tokio::test]
async fn a_space_s_threads_go_with_it_and_come_back_under_their_numbers() {
    let tree = tree().await;
    let (own, other) = asked(&tree).await;
    let child = tree.child.id.clone();

    let packed = pack(&tree.fixture.store().state(), &child, &BTreeSet::new()).unwrap();
    let threads = packed.threads.clone();
    (tree.fixture.store())
        .write(move |tx| leave(tx, &child).map(drop))
        .await
        .unwrap();

    assert_eq!(packed.threads.len(), 1);
    assert!(read(&tree, own.number).await.is_none());
    let kept = read(&tree, other.number).await.unwrap();
    assert!(kept.resolution.is_none(), "{kept:?}");
    let numbers: Vec<_> = kept.numbers.iter().map(|party| &party.space_id).collect();
    assert!(!numbers.contains(&&tree.child.id), "{numbers:?}");

    let (child, number) = (tree.child.id.clone(), own.number.space);
    (tree.fixture.store())
        .write(move |tx| {
            unpack(tx, &child, &threads, arrived(&BTreeMap::new()))?;
            records::number_space(tx, &child, number)
        })
        .await
        .unwrap();

    let own_here = read(&tree, own.number).await.unwrap();
    assert_eq!(own_here.name, own.name);
    assert_eq!(texts(&own_here), ["Postgres or SQLite?", "SQLite"]);
    assert!(own_here.resolution.is_none(), "{own_here:?}");
    assert_eq!(own_here.numbers.len(), 1, "{:?}", own_here.numbers);
}

#[tokio::test]
async fn an_arrival_replaces_the_threads_an_earlier_stay_left() {
    let tree = tree().await;
    let (own, _) = asked(&tree).await;
    let child = tree.child.id.clone();
    let threads = pack(&tree.fixture.store().state(), &child, &BTreeSet::new())
        .unwrap()
        .threads;

    (tree.fixture.store())
        .write(move |tx| unpack(tx, &child, &threads, arrived(&BTreeMap::new())))
        .await
        .unwrap();

    let state = tree.fixture.store().state();
    let numbered = records::ids_of_space(&state, &tree.child.id);
    assert_eq!(numbered.len(), 1, "{numbered:?}");
    assert_ne!(numbered[0], own.id);
}

/// The package of a moving space already carries its threads.
#[tokio::test]
async fn a_moving_space_takes_no_new_thread() {
    let tree = tree().await;
    let fixture = &tree.fixture;
    fixture.start_moving(&tree.child.id);

    let to = shoal_protocol::space_names::SpaceSelector::id(&tree.child.id);
    let refused = fixture
        .coordination
        .open_thread(
            &**fixture,
            crate::scope::Caller::root(),
            shoal_protocol::threads::ThreadOpening::named("Which port?"),
            Some(shoal_protocol::threads::ThreadKind::Question),
            Some(&to),
            &shoal_protocol::references::WrittenIn::HERE,
        )
        .await
        .unwrap_err();

    let reason = crate::refusal::Reason::of(&refused);
    assert_eq!(
        reason,
        Some(crate::refusal::Reason::MoveInProgress),
        "{refused:#}"
    );
    let state = fixture.store().state();
    let numbered = crate::threads::records::ids_of_space(&state, &tree.child.id);
    assert_eq!(numbered, Vec::<i64>::new());
}

#[tokio::test]
async fn a_post_names_the_arrived_copies_of_the_files_the_package_carries() {
    let tree = tree().await;
    let (own, _) = asked(&tree).await;
    let child = tree.child.id.clone();
    let post = own.posts[0].id;
    (tree.fixture.store())
        .write(move |tx| {
            post_files::set(tx, post, &[4, 5]);
            Ok(())
        })
        .await
        .unwrap();
    let state = tree.fixture.store().state();
    assert_eq!(posted_files(&state, &child), BTreeSet::from([4, 5]));
    let threads = pack(&state, &child, &BTreeSet::from([4])).unwrap().threads;

    (tree.fixture.store())
        .write(move |tx| {
            let files = BTreeMap::from([(4, 9)]);
            unpack(tx, &child, &threads, arrived(&files))
        })
        .await
        .unwrap();

    let state = tree.fixture.store().state();
    assert_eq!(posted_files(&state, &tree.child.id), BTreeSet::from([9]));
}

/// A pending review's comment waits for the review, which stays.
#[tokio::test]
async fn a_package_leaves_out_the_comments_of_a_pending_review() {
    let tree = tree().await;
    let (child, reviewer) = (tree.child.id.clone(), tree.sibling.id.clone());
    (tree.fixture.store())
        .write(move |tx| {
            let comment = crate::threads::findings::FindingThread {
                review: shoal_protocol::reviews::ReviewId(1),
                reviewer: &reviewer,
                workspace: &child,
                severity: shoal_protocol::reviews::Severity::Blocker,
                title: "Unclear",
                body: "Name it.",
                code: Vec::new(),
            };
            crate::threads::findings::open(tx, &comment).map(drop)
        })
        .await
        .unwrap();

    let packed = pack(
        &tree.fixture.store().state(),
        &tree.child.id,
        &BTreeSet::new(),
    )
    .unwrap();

    assert_eq!(packed.threads, Vec::<serde_json::Value>::new());
}
